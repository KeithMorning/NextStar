use sc_types::{CertifiedEpoch, Digest, SCHEMA_VERSION};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    error::Error,
    fmt,
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CrashPoint {
    BeforeWal,
    AfterWalSync,
    AfterManifestSync,
    AfterPointerSwitch,
}

#[derive(Debug)]
pub enum JournalError {
    Io(std::io::Error),
    Json(serde_json::Error),
    Corrupt(String),
    ParentMismatch {
        expected: Option<String>,
        actual: Option<String>,
    },
    StaleGeneration {
        expected: u64,
        actual: u64,
    },
    SimulatedCrash(CrashPoint),
}
impl fmt::Display for JournalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for JournalError {}
impl From<std::io::Error> for JournalError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<serde_json::Error> for JournalError {
    fn from(e: serde_json::Error) -> Self {
        Self::Json(e)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Checked<T> {
    value: T,
    checksum: Digest,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    schema_version: u16,
    sequence: u64,
    epoch: CertifiedEpoch,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pointer {
    schema_version: u16,
    sequence: u64,
    manifest_digest: Digest,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct LeaseState {
    sequence: u64,
    generations: BTreeMap<String, u64>,
}

fn checked<T: Serialize>(value: T) -> Result<Checked<T>, JournalError> {
    let checksum = Digest::sha256(&serde_json::to_vec(&value)?);
    Ok(Checked { value, checksum })
}

fn decode_checked<T: DeserializeOwned + Serialize>(
    bytes: &[u8],
    what: &str,
) -> Result<T, JournalError> {
    let c: Checked<T> =
        serde_json::from_slice(bytes).map_err(|_| JournalError::Corrupt(what.into()))?;
    let actual = Digest::sha256(&serde_json::to_vec(&c.value)?);
    if actual != c.checksum {
        return Err(JournalError::Corrupt(what.into()));
    }
    Ok(c.value)
}

pub struct Journal {
    root: PathBuf,
}

impl Journal {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, JournalError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(root.join("manifests"))?;
        Ok(Self { root })
    }

    pub fn recover(&self) -> Result<Option<CertifiedEpoch>, JournalError> {
        self.verify_wal()?;
        let mut pointers = Vec::new();
        for slot in 0..=1 {
            let path = self.root.join(format!("pointer.{slot}"));
            if !path.exists() {
                continue;
            }
            if let Ok(p) = decode_checked::<Pointer>(&fs::read(&path)?, "pointer")
                && p.schema_version == SCHEMA_VERSION
            {
                pointers.push(p);
            }
        }
        pointers.sort_by_key(|p| std::cmp::Reverse(p.sequence));
        for pointer in pointers {
            let path = self
                .root
                .join("manifests")
                .join(format!("{}.json", pointer.sequence));
            let Ok(bytes) = fs::read(path) else { continue };
            if Digest::sha256(&bytes) != pointer.manifest_digest {
                continue;
            }
            let Ok(manifest) = decode_checked::<Manifest>(&bytes, "manifest") else {
                continue;
            };
            if manifest.schema_version == SCHEMA_VERSION && manifest.sequence == pointer.sequence {
                return Ok(Some(manifest.epoch));
            }
        }
        Ok(None)
    }

    pub fn commit(
        &self,
        epoch: &CertifiedEpoch,
        expected_generation: u64,
        crash: Option<CrashPoint>,
    ) -> Result<(), JournalError> {
        let current = self.recover()?;
        if current.as_ref().map(|e| &e.epoch_id) == Some(&epoch.epoch_id) {
            if current.as_ref() == Some(epoch) {
                return Ok(());
            }
            return Err(JournalError::Corrupt(
                "same epoch id with different content".into(),
            ));
        }
        let actual_parent = current.as_ref().map(|e| e.epoch_id.clone());
        if epoch.parent_epoch_id != actual_parent {
            return Err(JournalError::ParentMismatch {
                expected: actual_parent,
                actual: epoch.parent_epoch_id.clone(),
            });
        }
        if epoch.lease_generation != expected_generation {
            return Err(JournalError::StaleGeneration {
                expected: expected_generation,
                actual: epoch.lease_generation,
            });
        }
        if crash == Some(CrashPoint::BeforeWal) {
            return Err(JournalError::SimulatedCrash(CrashPoint::BeforeWal));
        }
        self.append_wal(epoch)?;
        if crash == Some(CrashPoint::AfterWalSync) {
            return Err(JournalError::SimulatedCrash(CrashPoint::AfterWalSync));
        }
        let sequence = self.current_sequence()?.unwrap_or(0) + 1;
        let manifest_bytes = serde_json::to_vec(&checked(Manifest {
            schema_version: SCHEMA_VERSION,
            sequence,
            epoch: epoch.clone(),
        })?)?;
        let manifest_path = self.root.join("manifests").join(format!("{sequence}.json"));
        write_new_synced(&manifest_path, &manifest_bytes)?;
        if crash == Some(CrashPoint::AfterManifestSync) {
            return Err(JournalError::SimulatedCrash(CrashPoint::AfterManifestSync));
        }
        let pointer = checked(Pointer {
            schema_version: SCHEMA_VERSION,
            sequence,
            manifest_digest: Digest::sha256(&manifest_bytes),
        })?;
        let pointer_path = self.root.join(format!("pointer.{}", sequence % 2));
        write_replace_synced(&pointer_path, &serde_json::to_vec(&pointer)?)?;
        sync_dir(&self.root)?;
        if crash == Some(CrashPoint::AfterPointerSwitch) {
            return Err(JournalError::SimulatedCrash(CrashPoint::AfterPointerSwitch));
        }
        Ok(())
    }

    pub fn issue_lease(&self, capsule_id: &str, generation: u64) -> Result<(), JournalError> {
        let mut state = self.recover_leases()?;
        let current = state.generations.get(capsule_id).copied().unwrap_or(0);
        if generation < current {
            return Err(JournalError::StaleGeneration {
                expected: current,
                actual: generation,
            });
        }
        if generation == current {
            return Ok(());
        }
        state.sequence += 1;
        state.generations.insert(capsule_id.into(), generation);
        let bytes = serde_json::to_vec(&checked(state.clone())?)?;
        let path = self
            .root
            .join(format!("leases.{}.json", state.sequence % 2));
        write_replace_synced(&path, &bytes)?;
        sync_dir(&self.root)
    }

    pub fn current_lease_generation(&self, capsule_id: &str) -> Result<Option<u64>, JournalError> {
        Ok(self.recover_leases()?.generations.get(capsule_id).copied())
    }

    fn recover_leases(&self) -> Result<LeaseState, JournalError> {
        let mut states = Vec::new();
        for slot in 0..=1 {
            let path = self.root.join(format!("leases.{slot}.json"));
            if let Ok(bytes) = fs::read(path)
                && let Ok(state) = decode_checked::<LeaseState>(&bytes, "leases")
            {
                states.push(state);
            }
        }
        states.sort_by_key(|s| std::cmp::Reverse(s.sequence));
        Ok(states.into_iter().next().unwrap_or_default())
    }

    fn current_sequence(&self) -> Result<Option<u64>, JournalError> {
        let mut max = None;
        for slot in 0..=1 {
            let path = self.root.join(format!("pointer.{slot}"));
            if !path.exists() {
                continue;
            }
            if let Ok(p) = decode_checked::<Pointer>(&fs::read(path)?, "pointer") {
                max = Some(max.map_or(p.sequence, |m: u64| m.max(p.sequence)));
            }
        }
        Ok(max)
    }

    fn append_wal(&self, epoch: &CertifiedEpoch) -> Result<(), JournalError> {
        let mut f = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join("wal.jsonl"))?;
        serde_json::to_writer(&mut f, &checked(epoch.clone())?)?;
        f.write_all(b"\n")?;
        f.sync_all()?;
        Ok(())
    }

    pub fn verify_wal(&self) -> Result<Vec<CertifiedEpoch>, JournalError> {
        let path = self.root.join("wal.jsonl");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let mut result = Vec::new();
        for line in BufReader::new(fs::File::open(path)?).split(b'\n') {
            let line = line?;
            if line.is_empty() {
                continue;
            }
            result.push(decode_checked(&line, "wal")?);
        }
        Ok(result)
    }

    #[cfg(test)]
    fn manifest_path(&self, sequence: u64) -> PathBuf {
        self.root.join("manifests").join(format!("{sequence}.json"))
    }
}

fn write_new_synced(path: &Path, bytes: &[u8]) -> Result<(), JournalError> {
    let mut f = OpenOptions::new().create_new(true).write(true).open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn write_replace_synced(path: &Path, bytes: &[u8]) -> Result<(), JournalError> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    if path.exists() {
        fs::remove_file(path)?;
    }
    fs::rename(tmp, path)?;
    Ok(())
}

#[cfg(unix)]
fn sync_dir(path: &Path) -> Result<(), JournalError> {
    fs::File::open(path)?.sync_all()?;
    Ok(())
}
#[cfg(not(unix))]
fn sync_dir(_path: &Path) -> Result<(), JournalError> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sc-journal-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }
    fn epoch(id: &str, parent: Option<&str>, generation: u64) -> CertifiedEpoch {
        CertifiedEpoch {
            schema_version: SCHEMA_VERSION,
            epoch_id: id.into(),
            parent_epoch_id: parent.map(str::to_string),
            state_root: Digest::sha256(id.as_bytes()),
            attempt_id: format!("attempt-{id}"),
            lease_generation: generation,
            evidence_digest: Digest::sha256(b"evidence"),
            policy_satisfaction: "DeterministicReplay/v1".into(),
        }
    }

    #[test]
    fn commit_is_idempotent_and_parent_bound() {
        let root = temp();
        let j = Journal::open(&root).unwrap();
        let e1 = epoch("e1", None, 1);
        j.commit(&e1, 1, None).unwrap();
        j.commit(&e1, 1, None).unwrap();
        assert_eq!(j.verify_wal().unwrap().len(), 1);
        assert!(matches!(
            j.commit(&epoch("e2", Some("wrong"), 2), 2, None),
            Err(JournalError::ParentMismatch { .. })
        ));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn crash_boundaries_expose_only_old_or_complete_new() {
        for point in [
            CrashPoint::BeforeWal,
            CrashPoint::AfterWalSync,
            CrashPoint::AfterManifestSync,
            CrashPoint::AfterPointerSwitch,
        ] {
            let root = temp();
            let j = Journal::open(&root).unwrap();
            let e = epoch("e1", None, 1);
            assert!(matches!(
                j.commit(&e, 1, Some(point)),
                Err(JournalError::SimulatedCrash(_))
            ));
            let recovered = j.recover().unwrap();
            if point == CrashPoint::AfterPointerSwitch {
                assert_eq!(recovered, Some(e));
            } else {
                assert_eq!(recovered, None);
            }
            fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn stale_generation_cannot_commit() {
        let root = temp();
        let j = Journal::open(&root).unwrap();
        assert!(matches!(
            j.commit(&epoch("e1", None, 1), 2, None),
            Err(JournalError::StaleGeneration { .. })
        ));
        assert_eq!(j.recover().unwrap(), None);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_new_manifest_falls_back_to_old_epoch() {
        let root = temp();
        let j = Journal::open(&root).unwrap();
        let e1 = epoch("e1", None, 1);
        let e2 = epoch("e2", Some("e1"), 2);
        j.commit(&e1, 1, None).unwrap();
        j.commit(&e2, 2, None).unwrap();
        fs::write(j.manifest_path(2), b"corrupt").unwrap();
        assert_eq!(j.recover().unwrap(), Some(e1));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupt_wal_is_detected() {
        let root = temp();
        let j = Journal::open(&root).unwrap();
        j.commit(&epoch("e1", None, 1), 1, None).unwrap();
        fs::write(root.join("wal.jsonl"), b"bitflip\n").unwrap();
        assert!(matches!(j.recover(), Err(JournalError::Corrupt(_))));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn lease_generation_survives_restart_and_rejects_older_issue() {
        let root = temp();
        {
            let j = Journal::open(&root).unwrap();
            j.issue_lease("capsule", 3).unwrap();
        }
        {
            let j = Journal::open(&root).unwrap();
            assert_eq!(j.current_lease_generation("capsule").unwrap(), Some(3));
            assert!(matches!(
                j.issue_lease("capsule", 2),
                Err(JournalError::StaleGeneration {
                    expected: 3,
                    actual: 2
                })
            ));
        }
        fs::remove_dir_all(root).unwrap();
    }
}
