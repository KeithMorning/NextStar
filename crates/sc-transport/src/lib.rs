use sc_types::{Digest, SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferMessage {
    pub schema_version: u16,
    pub message_id: String,
    pub idempotency_key: String,
    pub from_node: String,
    pub to_node: String,
    pub object_digest: Digest,
    pub attempt_id: String,
    pub lease_generation: u64,
    pub priority: u8,
    pub expires_mission_ms: u64,
    pub payload: Vec<u8>,
}
impl TransferMessage {
    pub fn validate(&self) -> Result<(), TransportError> {
        if self.schema_version != SCHEMA_VERSION
            || self.message_id.is_empty()
            || self.idempotency_key.is_empty()
            || self.from_node == self.to_node
            || !self.object_digest.verify(&self.payload)
        {
            return Err(TransportError::InvalidMessage);
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct OutboxEntry {
    message: TransferMessage,
    delivered: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    outbox: BTreeMap<String, OutboxEntry>,
    inbox: BTreeMap<String, TransferMessage>,
    seen_keys: BTreeSet<String>,
    latest_generation: BTreeMap<String, u64>,
}
#[derive(Clone, Copy, Debug)]
pub struct QueueLimits {
    pub max_messages: usize,
    pub max_bytes: usize,
}
#[derive(Debug, PartialEq, Eq)]
pub enum TransportError {
    Io(String),
    Json(String),
    Corrupt,
    InvalidMessage,
    QueueFull,
    Expired,
    WrongDestination,
    StaleGeneration { latest: u64, actual: u64 },
    NotFound,
}
impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for TransportError {}
#[derive(Serialize, Deserialize)]
struct CheckedState {
    sequence: u64,
    state: State,
    checksum: Digest,
}
pub struct DurableMailbox {
    node_id: String,
    root: PathBuf,
    sequence: u64,
    state: State,
    limits: QueueLimits,
}
impl DurableMailbox {
    pub fn open(
        root: impl AsRef<Path>,
        node_id: impl Into<String>,
        limits: QueueLimits,
    ) -> Result<Self, TransportError> {
        let root = root.as_ref();
        fs::create_dir_all(root).map_err(io)?;
        let mut recovered = Vec::new();
        for slot in 0..=1 {
            let path = root.join(format!("mailbox.{slot}.json"));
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
            node_id: node_id.into(),
            root: root.to_path_buf(),
            sequence,
            state,
            limits,
        })
    }
    pub fn enqueue(&mut self, message: TransferMessage) -> Result<(), TransportError> {
        message.validate()?;
        if message.from_node != self.node_id {
            return Err(TransportError::WrongDestination);
        }
        if let Some(existing) = self.state.outbox.get(&message.message_id) {
            return if existing.message == message {
                Ok(())
            } else {
                Err(TransportError::InvalidMessage)
            };
        }
        let bytes = self
            .state
            .outbox
            .values()
            .filter(|e| !e.delivered)
            .map(|e| e.message.payload.len())
            .sum::<usize>();
        let count = self.state.outbox.values().filter(|e| !e.delivered).count();
        if count >= self.limits.max_messages
            || bytes.saturating_add(message.payload.len()) > self.limits.max_bytes
        {
            return Err(TransportError::QueueFull);
        }
        self.state.outbox.insert(
            message.message_id.clone(),
            OutboxEntry {
                message,
                delivered: false,
            },
        );
        self.persist()
    }
    pub fn pending_for(&self, to: &str, now: u64) -> Vec<TransferMessage> {
        let mut messages: Vec<_> = self
            .state
            .outbox
            .values()
            .filter(|e| {
                !e.delivered && e.message.to_node == to && e.message.expires_mission_ms > now
            })
            .map(|e| e.message.clone())
            .collect();
        messages.sort_by_key(|m| (std::cmp::Reverse(m.priority), m.message_id.clone()));
        messages
    }
    pub fn receive_durable(
        &mut self,
        message: TransferMessage,
        now: u64,
    ) -> Result<bool, TransportError> {
        message.validate()?;
        if message.to_node != self.node_id {
            return Err(TransportError::WrongDestination);
        }
        if message.expires_mission_ms <= now {
            return Err(TransportError::Expired);
        }
        if self.state.seen_keys.contains(&message.idempotency_key) {
            return Ok(false);
        }
        let latest = self
            .state
            .latest_generation
            .get(&message.attempt_id)
            .copied()
            .unwrap_or(0);
        if message.lease_generation < latest {
            return Err(TransportError::StaleGeneration {
                latest,
                actual: message.lease_generation,
            });
        }
        let bytes = self
            .state
            .inbox
            .values()
            .map(|m| m.payload.len())
            .sum::<usize>();
        if self.state.inbox.len() >= self.limits.max_messages
            || bytes.saturating_add(message.payload.len()) > self.limits.max_bytes
        {
            return Err(TransportError::QueueFull);
        }
        self.state
            .latest_generation
            .insert(message.attempt_id.clone(), message.lease_generation);
        self.state.seen_keys.insert(message.idempotency_key.clone());
        self.state.inbox.insert(message.message_id.clone(), message);
        self.persist()?;
        Ok(true)
    }
    pub fn acknowledge_delivery(&mut self, message_id: &str) -> Result<(), TransportError> {
        let entry = self
            .state
            .outbox
            .get_mut(message_id)
            .ok_or(TransportError::NotFound)?;
        if entry.delivered {
            return Ok(());
        }
        entry.delivered = true;
        self.persist()
    }
    pub fn inbox(&self) -> impl Iterator<Item = &TransferMessage> {
        self.state.inbox.values()
    }
    pub fn pending_count(&self) -> usize {
        self.state.outbox.values().filter(|e| !e.delivered).count()
    }
    fn persist(&mut self) -> Result<(), TransportError> {
        let sequence = self.sequence + 1;
        let state_bytes = serde_json::to_vec(&(sequence, &self.state)).map_err(json)?;
        let checked = CheckedState {
            sequence,
            state: self.state.clone(),
            checksum: Digest::sha256(&state_bytes),
        };
        let path = self.root.join(format!("mailbox.{}.json", sequence % 2));
        let tmp = self.root.join(format!("mailbox.{}.tmp", sequence % 2));
        {
            let mut f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&tmp)
                .map_err(io)?;
            serde_json::to_writer(&mut f, &checked).map_err(json)?;
            f.flush().map_err(io)?;
            f.sync_all().map_err(io)?;
        }
        if path.exists() {
            fs::remove_file(&path).map_err(io)?
        }
        fs::rename(tmp, path).map_err(io)?;
        self.sequence = sequence;
        Ok(())
    }
}
pub fn transfer_window(
    sender: &mut DurableMailbox,
    receiver: &mut DurableMailbox,
    now: u64,
    mut capacity_bytes: u64,
) -> Result<usize, TransportError> {
    let mut delivered = 0;
    for message in sender.pending_for(&receiver.node_id, now) {
        if message.payload.len() as u64 > capacity_bytes {
            continue;
        }
        receiver.receive_durable(message.clone(), now)?;
        sender.acknowledge_delivery(&message.message_id)?;
        capacity_bytes -= message.payload.len() as u64;
        delivered += 1;
    }
    Ok(delivered)
}
fn decode(bytes: &[u8]) -> Result<(u64, State), TransportError> {
    let checked: CheckedState =
        serde_json::from_slice(bytes).map_err(|_| TransportError::Corrupt)?;
    let actual =
        Digest::sha256(&serde_json::to_vec(&(checked.sequence, &checked.state)).map_err(json)?);
    if actual != checked.checksum {
        return Err(TransportError::Corrupt);
    }
    Ok((checked.sequence, checked.state))
}
fn io(e: std::io::Error) -> TransportError {
    TransportError::Io(e.to_string())
}
fn json(e: serde_json::Error) -> TransportError {
    TransportError::Json(e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    fn root(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sc-transport-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn limits() -> QueueLimits {
        QueueLimits {
            max_messages: 8,
            max_bytes: 1024,
        }
    }
    fn msg(id: &str, generation: u64) -> TransferMessage {
        let payload = id.as_bytes().to_vec();
        TransferMessage {
            schema_version: SCHEMA_VERSION,
            message_id: id.into(),
            idempotency_key: format!("key-{id}"),
            from_node: "a".into(),
            to_node: "b".into(),
            object_digest: Digest::sha256(&payload),
            attempt_id: "attempt".into(),
            lease_generation: generation,
            priority: 1,
            expires_mission_ms: 100,
            payload,
        }
    }
    #[test]
    fn duplicate_delivery_and_restarts_are_safe() {
        let ar = root("a");
        let br = root("b");
        {
            let mut a = DurableMailbox::open(&ar, "a", limits()).unwrap();
            a.enqueue(msg("m", 2)).unwrap();
            let mut b = DurableMailbox::open(&br, "b", limits()).unwrap();
            assert_eq!(transfer_window(&mut a, &mut b, 1, 100).unwrap(), 1);
            assert_eq!(transfer_window(&mut a, &mut b, 1, 100).unwrap(), 0);
        }
        let a = DurableMailbox::open(&ar, "a", limits()).unwrap();
        let b = DurableMailbox::open(&br, "b", limits()).unwrap();
        assert_eq!(a.pending_count(), 0);
        assert_eq!(b.inbox().count(), 1);
        fs::remove_dir_all(ar).unwrap();
        fs::remove_dir_all(br).unwrap();
    }
    #[test]
    fn reordered_old_generation_is_rejected() {
        let br = root("stale");
        let mut b = DurableMailbox::open(&br, "b", limits()).unwrap();
        b.receive_durable(msg("new", 3), 1).unwrap();
        assert_eq!(
            b.receive_durable(msg("old", 2), 1),
            Err(TransportError::StaleGeneration {
                latest: 3,
                actual: 2
            })
        );
        assert_eq!(b.inbox().count(), 1);
        fs::remove_dir_all(br).unwrap();
    }
    #[test]
    fn bounded_queue_rejects_overflow() {
        let ar = root("bound");
        let mut a = DurableMailbox::open(
            &ar,
            "a",
            QueueLimits {
                max_messages: 1,
                max_bytes: 3,
            },
        )
        .unwrap();
        a.enqueue(msg("one", 1)).unwrap();
        assert_eq!(a.enqueue(msg("two", 2)), Err(TransportError::QueueFull));
        fs::remove_dir_all(ar).unwrap();
    }
    #[test]
    fn corrupt_latest_snapshot_falls_back_and_replays_delivery() {
        let ar = root("fallback");
        {
            let mut a = DurableMailbox::open(&ar, "a", limits()).unwrap();
            a.enqueue(msg("m", 1)).unwrap();
            a.acknowledge_delivery("m").unwrap();
        }
        fs::write(ar.join("mailbox.0.json"), b"corrupt").unwrap();
        let a = DurableMailbox::open(&ar, "a", limits()).unwrap();
        assert_eq!(a.pending_count(), 1);
        fs::remove_dir_all(ar).unwrap();
    }
    #[test]
    fn expired_message_is_not_accepted() {
        let br = root("expired");
        let mut b = DurableMailbox::open(&br, "b", limits()).unwrap();
        assert_eq!(
            b.receive_durable(msg("m", 1), 100),
            Err(TransportError::Expired)
        );
        assert_eq!(b.inbox().count(), 0);
        fs::remove_dir_all(br).unwrap();
    }
}
