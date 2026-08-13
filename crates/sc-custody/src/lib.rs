use sc_types::{CustodyObject, CustodyReceipt, Digest, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
    fs::{self, OpenOptions},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransferPhase {
    Offered,
    Accepted,
    ReceiptDurable,
    Released,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferRecord {
    pub object: CustodyObject,
    pub phase: TransferPhase,
    pub receiver_persisted: bool,
    pub receipt: Option<CustodyReceipt>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    records: BTreeMap<String, TransferRecord>,
    idempotency_keys: BTreeSet<String>,
}

#[derive(Debug)]
pub enum CustodyError {
    Io(std::io::Error),
    Json(serde_json::Error),
    NotFound,
    Conflict(String),
    StaleGeneration { expected: u64, actual: u64 },
    NotDurable,
    Corrupt,
}
impl fmt::Display for CustodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for CustodyError {}
impl From<std::io::Error> for CustodyError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<serde_json::Error> for CustodyError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

#[derive(Serialize, Deserialize)]
struct CheckedState {
    sequence: u64,
    state: State,
    checksum: Digest,
}
pub struct CustodyJournal {
    root: PathBuf,
    sequence: u64,
    state: State,
}
impl CustodyJournal {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, CustodyError> {
        let root = root.as_ref();
        fs::create_dir_all(root)?;
        let mut recovered = Vec::new();
        for slot in 0..=1 {
            let path = root.join(format!("custody.{slot}.json"));
            if let Ok(bytes) = fs::read(path)
                && let Ok((sequence, state)) = decode(&bytes)
            {
                recovered.push((sequence, state));
            }
        }
        recovered.sort_by_key(|(sequence, _)| std::cmp::Reverse(*sequence));
        let (sequence, state) = recovered
            .into_iter()
            .next()
            .unwrap_or((0, State::default()));
        Ok(Self {
            root: root.to_path_buf(),
            sequence,
            state,
        })
    }
    pub fn offer(
        &mut self,
        key: &str,
        object: CustodyObject,
    ) -> Result<TransferRecord, CustodyError> {
        if object.schema_version != SCHEMA_VERSION {
            return Err(CustodyError::Conflict("schema".into()));
        }
        if self.state.idempotency_keys.contains(key) {
            return self
                .state
                .records
                .get(&object.custody_id)
                .cloned()
                .ok_or_else(|| {
                    CustodyError::Conflict("idempotency key already binds another operation".into())
                });
        }
        if let Some(existing) = self.state.records.get(&object.custody_id) {
            if existing.object == object {
                return Ok(existing.clone());
            }
            return Err(CustodyError::Conflict(object.custody_id));
        }
        let custody_id = object.custody_id.clone();
        self.apply_once(key, |s| {
            s.records.insert(
                object.custody_id.clone(),
                TransferRecord {
                    object,
                    phase: TransferPhase::Offered,
                    receiver_persisted: false,
                    receipt: None,
                },
            );
            Ok(())
        })?;
        Ok(self
            .state
            .records
            .get(&custody_id)
            .expect("inserted record")
            .clone())
    }
    pub fn accept(
        &mut self,
        key: &str,
        custody_id: &str,
        generation: u64,
        receiver_persisted: bool,
    ) -> Result<TransferRecord, CustodyError> {
        if !receiver_persisted {
            return Err(CustodyError::NotDurable);
        }
        self.transition(key, custody_id, generation, |r| {
            r.receiver_persisted |= receiver_persisted;
            if r.receiver_persisted {
                r.phase = TransferPhase::Accepted;
            }
            Ok(())
        })
    }
    pub fn record_receipt(
        &mut self,
        key: &str,
        receipt: CustodyReceipt,
    ) -> Result<TransferRecord, CustodyError> {
        if receipt.schema_version != SCHEMA_VERSION || receipt.receipt_id.is_empty() {
            return Err(CustodyError::Conflict("receipt schema or identity".into()));
        }
        let id = receipt.custody_id.clone();
        self.transition(key, &id, receipt.generation, |r| {
            if receipt.object_digest != r.object.object_digest
                || receipt.receiver != r.object.target_custodian
            {
                return Err(CustodyError::Conflict("receipt binding".into()));
            }
            if !r.receiver_persisted || !receipt.durable {
                return Err(CustodyError::NotDurable);
            }
            r.phase = TransferPhase::ReceiptDurable;
            r.receipt = Some(receipt);
            Ok(())
        })
    }
    pub fn release_sender_copy(
        &mut self,
        key: &str,
        custody_id: &str,
        generation: u64,
    ) -> Result<TransferRecord, CustodyError> {
        self.transition(key, custody_id, generation, |r| {
            if r.phase != TransferPhase::ReceiptDurable {
                return Err(CustodyError::NotDurable);
            }
            r.phase = TransferPhase::Released;
            Ok(())
        })
    }
    pub fn get(&self, id: &str) -> Option<&TransferRecord> {
        self.state.records.get(id)
    }
    fn transition<F>(
        &mut self,
        key: &str,
        id: &str,
        generation: u64,
        f: F,
    ) -> Result<TransferRecord, CustodyError>
    where
        F: FnOnce(&mut TransferRecord) -> Result<(), CustodyError>,
    {
        if self.state.idempotency_keys.contains(key) {
            return self
                .state
                .records
                .get(id)
                .cloned()
                .ok_or(CustodyError::NotFound);
        }
        let r = self
            .state
            .records
            .get_mut(id)
            .ok_or(CustodyError::NotFound)?;
        if generation != r.object.generation {
            return Err(CustodyError::StaleGeneration {
                expected: r.object.generation,
                actual: generation,
            });
        }
        f(r)?;
        self.state.idempotency_keys.insert(key.into());
        self.persist()?;
        Ok(self.state.records.get(id).expect("record exists").clone())
    }
    fn apply_once<F>(&mut self, key: &str, f: F) -> Result<(), CustodyError>
    where
        F: FnOnce(&mut State) -> Result<(), CustodyError>,
    {
        if self.state.idempotency_keys.contains(key) {
            return Ok(());
        }
        f(&mut self.state)?;
        self.state.idempotency_keys.insert(key.into());
        self.persist()
    }
    fn persist(&mut self) -> Result<(), CustodyError> {
        let sequence = self.sequence + 1;
        let state_bytes = serde_json::to_vec(&(sequence, &self.state))?;
        let checked = CheckedState {
            sequence,
            checksum: Digest::sha256(&state_bytes),
            state: self.state.clone(),
        };
        let path = self.root.join(format!("custody.{}.json", sequence % 2));
        let tmp = self.root.join(format!("custody.{}.tmp", sequence % 2));
        {
            let mut f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&tmp)?;
            serde_json::to_writer(&mut f, &checked)?;
            f.sync_all()?;
        }
        if path.exists() {
            fs::remove_file(&path)?
        }
        fs::rename(tmp, path)?;
        self.sequence = sequence;
        Ok(())
    }
}
fn decode(bytes: &[u8]) -> Result<(u64, State), CustodyError> {
    let checked: CheckedState = serde_json::from_slice(bytes).map_err(|_| CustodyError::Corrupt)?;
    let actual = Digest::sha256(&serde_json::to_vec(&(checked.sequence, &checked.state))?);
    if actual != checked.checksum {
        return Err(CustodyError::Corrupt);
    }
    Ok((checked.sequence, checked.state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sc-custody-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn object() -> CustodyObject {
        CustodyObject {
            schema_version: SCHEMA_VERSION,
            custody_id: "c1".into(),
            object_digest: Digest::sha256(b"data"),
            current_custodian: "a".into(),
            target_custodian: "b".into(),
            expires_mission_ms: None,
            generation: 2,
        }
    }
    fn receipt(durable: bool) -> CustodyReceipt {
        CustodyReceipt {
            schema_version: SCHEMA_VERSION,
            receipt_id: "r1".into(),
            custody_id: "c1".into(),
            object_digest: Digest::sha256(b"data"),
            generation: 2,
            durable,
            receiver: "b".into(),
        }
    }
    #[test]
    fn duplicate_protocol_is_idempotent_across_restart() {
        let root = temp();
        {
            let mut j = CustodyJournal::open(&root).unwrap();
            j.offer("offer", object()).unwrap();
            j.offer("offer", object()).unwrap();
            j.accept("accept", "c1", 2, true).unwrap();
            j.record_receipt("receipt", receipt(true)).unwrap();
            j.release_sender_copy("release", "c1", 2).unwrap();
        }
        {
            let mut j = CustodyJournal::open(&root).unwrap();
            assert_eq!(
                j.release_sender_copy("release", "c1", 2).unwrap().phase,
                TransferPhase::Released
            );
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn cannot_release_before_durable_receipt() {
        let root = temp();
        let mut j = CustodyJournal::open(&root).unwrap();
        j.offer("o", object()).unwrap();
        j.accept("a", "c1", 2, true).unwrap();
        assert!(matches!(
            j.record_receipt("r", receipt(false)),
            Err(CustodyError::NotDurable)
        ));
        assert!(matches!(
            j.release_sender_copy("x", "c1", 2),
            Err(CustodyError::NotDurable)
        ));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn stale_generation_is_rejected() {
        let root = temp();
        let mut j = CustodyJournal::open(&root).unwrap();
        j.offer("o", object()).unwrap();
        assert!(matches!(
            j.accept("a", "c1", 1, true),
            Err(CustodyError::StaleGeneration { .. })
        ));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn corrupt_latest_snapshot_falls_back_to_prior_durable_phase() {
        let root = temp();
        {
            let mut j = CustodyJournal::open(&root).unwrap();
            j.offer("o", object()).unwrap();
            j.accept("a", "c1", 2, true).unwrap();
        }
        fs::write(root.join("custody.0.json"), b"corrupt").unwrap();
        let j = CustodyJournal::open(&root).unwrap();
        assert_eq!(j.get("c1").unwrap().phase, TransferPhase::Offered);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn accept_is_not_recorded_before_receiver_persistence() {
        let root = temp();
        let mut j = CustodyJournal::open(&root).unwrap();
        j.offer("o", object()).unwrap();
        assert!(matches!(
            j.accept("a", "c1", 2, false),
            Err(CustodyError::NotDurable)
        ));
        assert_eq!(
            j.accept("a", "c1", 2, true).unwrap().phase,
            TransferPhase::Accepted
        );
        fs::remove_dir_all(root).unwrap();
    }
}
