use sc_types::{Digest, ObjectManifest, SCHEMA_VERSION};
use std::{
    error::Error,
    fmt,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub enum StoreError {
    Io(std::io::Error),
    Corrupt { expected: Digest, actual: Digest },
    InvalidManifest(String),
}
impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for StoreError {}
impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

pub struct ObjectStore {
    root: PathBuf,
}

impl ObjectStore {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, StoreError> {
        let root = root.as_ref().to_path_buf();
        fs::create_dir_all(root.join("objects"))?;
        Ok(Self { root })
    }

    pub fn put(
        &self,
        bytes: &[u8],
        attempt_id: &str,
        generation: u64,
        parent: Option<String>,
    ) -> Result<ObjectManifest, StoreError> {
        let digest = Digest::sha256(bytes);
        let path = self.path_for(&digest);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(bytes)?;
                f.sync_all()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                self.read(&digest)?;
            }
            Err(e) => return Err(e.into()),
        }
        Ok(ObjectManifest {
            schema_version: SCHEMA_VERSION,
            object_id: digest.0.clone(),
            length: bytes.len() as u64,
            content_digest: digest,
            creation_attempt_id: attempt_id.into(),
            generation,
            parent_object_id: parent,
        })
    }

    pub fn read(&self, digest: &Digest) -> Result<Vec<u8>, StoreError> {
        let mut bytes = Vec::new();
        fs::File::open(self.path_for(digest))?.read_to_end(&mut bytes)?;
        let actual = Digest::sha256(&bytes);
        if actual != *digest {
            return Err(StoreError::Corrupt {
                expected: digest.clone(),
                actual,
            });
        }
        Ok(bytes)
    }

    pub fn verify_manifest(&self, manifest: &ObjectManifest) -> Result<Vec<u8>, StoreError> {
        if manifest.schema_version != SCHEMA_VERSION {
            return Err(StoreError::InvalidManifest("schema".into()));
        }
        let bytes = self.read(&manifest.content_digest)?;
        if bytes.len() as u64 != manifest.length {
            return Err(StoreError::InvalidManifest("length".into()));
        }
        Ok(bytes)
    }

    pub fn path_for(&self, digest: &Digest) -> PathBuf {
        self.root.join("objects").join(&digest.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(1);
    fn temp() -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "sc-object-store-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn immutable_round_trip_and_duplicate_put() {
        let root = temp();
        let store = ObjectStore::open(&root).unwrap();
        let a = store.put(b"abc", "a1", 1, None).unwrap();
        let b = store.put(b"abc", "a2", 2, None).unwrap();
        assert_eq!(a.content_digest, b.content_digest);
        assert_eq!(store.verify_manifest(&a).unwrap(), b"abc");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bit_flip_is_detected() {
        let root = temp();
        let store = ObjectStore::open(&root).unwrap();
        let m = store.put(b"abc", "a", 1, None).unwrap();
        fs::write(store.path_for(&m.content_digest), b"abd").unwrap();
        assert!(matches!(
            store.read(&m.content_digest),
            Err(StoreError::Corrupt { .. })
        ));
        fs::remove_dir_all(root).unwrap();
    }
}
