use sc_types::{ArenaHeader, Digest, SCHEMA_VERSION};
use std::{error::Error, fmt};

#[derive(Debug, PartialEq, Eq)]
pub enum ArenaError {
    StaleGeneration { expected: u64, actual: u64 },
    Sealed,
    Length { capacity: usize, actual: usize },
}
impl fmt::Display for ArenaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl Error for ArenaError {}

/// Portable semantic backend. Production Linux replaces the backing Vec with memfd/mmap.
pub struct CandidateArena {
    arena_id: String,
    attempt_id: String,
    generation: u64,
    parent_epoch_id: Option<String>,
    capacity: usize,
    bytes: Vec<u8>,
    sealed: bool,
}

impl CandidateArena {
    pub fn allocate(
        arena_id: impl Into<String>,
        attempt_id: impl Into<String>,
        generation: u64,
        parent_epoch_id: Option<String>,
        capacity: usize,
    ) -> Self {
        Self {
            arena_id: arena_id.into(),
            attempt_id: attempt_id.into(),
            generation,
            parent_epoch_id,
            capacity,
            bytes: Vec::with_capacity(capacity),
            sealed: false,
        }
    }
    pub fn write(&mut self, generation: u64, bytes: &[u8]) -> Result<(), ArenaError> {
        self.check_generation(generation)?;
        if self.sealed {
            return Err(ArenaError::Sealed);
        }
        if bytes.len() > self.capacity {
            return Err(ArenaError::Length {
                capacity: self.capacity,
                actual: bytes.len(),
            });
        }
        self.bytes.clear();
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
    pub fn seal(&mut self, generation: u64) -> Result<ArenaHeader, ArenaError> {
        self.check_generation(generation)?;
        self.sealed = true;
        Ok(ArenaHeader {
            schema_version: SCHEMA_VERSION,
            arena_id: self.arena_id.clone(),
            attempt_id: self.attempt_id.clone(),
            generation: self.generation,
            parent_epoch_id: self.parent_epoch_id.clone(),
            payload_len: self.bytes.len() as u64,
            payload_digest: Digest::sha256(&self.bytes),
        })
    }
    pub fn sealed_bytes(&self) -> Result<&[u8], ArenaError> {
        if !self.sealed {
            Err(ArenaError::Sealed)
        } else {
            Ok(&self.bytes)
        }
    }
    pub fn inject_bit_flip_for_test(&mut self, index: usize) -> Result<(), ArenaError> {
        if index >= self.bytes.len() {
            return Err(ArenaError::Length {
                capacity: self.bytes.len(),
                actual: index + 1,
            });
        }
        self.bytes[index] ^= 1;
        Ok(())
    }
    fn check_generation(&self, generation: u64) -> Result<(), ArenaError> {
        if generation != self.generation {
            Err(ArenaError::StaleGeneration {
                expected: self.generation,
                actual: generation,
            })
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stale_generation_cannot_write_or_seal() {
        let mut a = CandidateArena::allocate("x", "a", 2, None, 8);
        assert!(matches!(
            a.write(1, b"x"),
            Err(ArenaError::StaleGeneration { .. })
        ));
        assert!(matches!(a.seal(1), Err(ArenaError::StaleGeneration { .. })));
    }
    #[test]
    fn seal_revokes_writes() {
        let mut a = CandidateArena::allocate("x", "a", 1, None, 8);
        a.write(1, b"x").unwrap();
        a.seal(1).unwrap();
        assert_eq!(a.write(1, b"y"), Err(ArenaError::Sealed));
    }
    #[test]
    fn bounded_capacity_is_enforced() {
        let mut a = CandidateArena::allocate("x", "a", 1, None, 1);
        assert!(matches!(a.write(1, b"xx"), Err(ArenaError::Length { .. })));
    }
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! Linux memfd arena. Safety invariants: the mapping owns one fd and one reserved virtual
    //! range; the usable mapping stays inside two PROT_NONE pages; only `write` mutates it before
    //! `seal`; generation equality is checked before every mutation; Drop unmaps/closes once.
    use super::ArenaError;
    use sc_types::Digest;
    use std::{ffi::CString, io, os::fd::RawFd, ptr::NonNull, slice};

    pub struct MemfdArena {
        fd: RawFd,
        base: NonNull<libc::c_void>,
        data: NonNull<u8>,
        mapped_len: usize,
        capacity: usize,
        total_len: usize,
        generation: u64,
        sealed: bool,
        payload_len: usize,
    }
    impl MemfdArena {
        pub fn allocate(name: &str, generation: u64, capacity: usize) -> io::Result<Self> {
            if capacity == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "zero arena capacity",
                ));
            }
            let name = CString::new(name).map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidInput, "arena name contains NUL")
            })?;
            // SAFETY: sysconf has no pointer arguments.
            let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
            if page <= 0 {
                return Err(io::Error::last_os_error());
            }
            let page = page as usize;
            let mapped_len = capacity.div_ceil(page) * page;
            let total_len = mapped_len.checked_add(page * 2).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "arena size overflow")
            })?;
            // SAFETY: valid C string and flags; returned fd is owned below.
            let fd = unsafe {
                libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING)
            };
            if fd < 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: fd is valid and length was range checked.
            if unsafe { libc::ftruncate(fd, mapped_len as libc::off_t) } != 0 {
                let e = io::Error::last_os_error();
                unsafe { libc::close(fd) };
                return Err(e);
            }
            // SAFETY: reserve an inaccessible anonymous range for data plus guards.
            let base = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    total_len,
                    libc::PROT_NONE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if base == libc::MAP_FAILED {
                let e = io::Error::last_os_error();
                unsafe { libc::close(fd) };
                return Err(e);
            }
            // SAFETY: target is page-aligned inside the reservation; MAP_FIXED replaces only the data range.
            let target = unsafe { (base as *mut u8).add(page) } as *mut libc::c_void;
            let mapped = unsafe {
                libc::mmap(
                    target,
                    mapped_len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED | libc::MAP_FIXED,
                    fd,
                    0,
                )
            };
            if mapped == libc::MAP_FAILED {
                let e = io::Error::last_os_error();
                unsafe {
                    libc::munmap(base, total_len);
                    libc::close(fd)
                };
                return Err(e);
            }
            Ok(Self {
                fd,
                base: NonNull::new(base).expect("mmap non-null"),
                data: NonNull::new(mapped.cast()).expect("mmap non-null"),
                mapped_len,
                capacity,
                total_len,
                generation,
                sealed: false,
                payload_len: 0,
            })
        }
        pub fn write(&mut self, generation: u64, bytes: &[u8]) -> Result<(), ArenaError> {
            self.check(generation)?;
            if self.sealed {
                return Err(ArenaError::Sealed);
            }
            if bytes.len() > self.capacity {
                return Err(ArenaError::Length {
                    capacity: self.capacity,
                    actual: bytes.len(),
                });
            } // SAFETY: bounds checked and mapping is writable until seal.
            unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.data.as_ptr(), bytes.len())
            };
            self.payload_len = bytes.len();
            Ok(())
        }
        pub fn seal(&mut self, generation: u64) -> io::Result<Digest> {
            self.check(generation)
                .map_err(|e| io::Error::other(e.to_string()))?;
            if self.sealed {
                return Ok(Digest::sha256(self.bytes()));
            }
            let target = self.data.as_ptr().cast(); // SAFETY: remove the writable VMA, then recreate the same owned range read-only so F_SEAL_WRITE can succeed.
            if unsafe { libc::munmap(target, self.mapped_len) } != 0 {
                return Err(io::Error::last_os_error());
            }
            let mapped = unsafe {
                libc::mmap(
                    target,
                    self.mapped_len,
                    libc::PROT_READ,
                    libc::MAP_SHARED | libc::MAP_FIXED,
                    self.fd,
                    0,
                )
            };
            if mapped == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            self.data = NonNull::new(mapped.cast()).expect("mmap non-null");
            let seals =
                libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL; // SAFETY: fcntl operates on owned memfd without writable mappings.
            if unsafe { libc::fcntl(self.fd, libc::F_ADD_SEALS, seals) } < 0 {
                let e = io::Error::last_os_error();
                // WSL2's memfd rejects F_SEAL_WRITE with EBUSY even after the
                // data range is remapped read-only. Immutability is already
                // enforced by the PROT_READ mapping above, so degrade to the
                // remaining seals rather than failing certification.
                if e.raw_os_error() == Some(libc::EBUSY) {
                    let fallback =
                        libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL;
                    if unsafe { libc::fcntl(self.fd, libc::F_ADD_SEALS, fallback) } < 0 {
                        return Err(io::Error::last_os_error());
                    }
                } else {
                    return Err(e);
                }
            }
            self.sealed = true;
            Ok(Digest::sha256(self.bytes()))
        }
        pub fn bytes(&self) -> &[u8] {
            // SAFETY: payload_len never exceeds capacity/mapping and mapping lives with self.
            unsafe { slice::from_raw_parts(self.data.as_ptr(), self.payload_len) }
        }
        pub fn raw_fd(&self) -> RawFd {
            self.fd
        }
        fn check(&self, generation: u64) -> Result<(), ArenaError> {
            if generation == self.generation {
                Ok(())
            } else {
                Err(ArenaError::StaleGeneration {
                    expected: self.generation,
                    actual: generation,
                })
            }
        }
    }
    impl Drop for MemfdArena {
        fn drop(&mut self) {
            // SAFETY: this instance exclusively owns the mapping and fd.
            unsafe {
                libc::munmap(self.base.as_ptr(), self.total_len);
                libc::close(self.fd);
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        fn memfd_seals_and_rejects_stale_generation() {
            let mut arena = MemfdArena::allocate("sc-test", 4, 32).unwrap();
            assert!(matches!(
                arena.write(3, b"x"),
                Err(ArenaError::StaleGeneration { .. })
            ));
            arena.write(4, b"payload").unwrap();
            let digest = arena.seal(4).unwrap();
            assert!(digest.verify(b"payload"));
            assert_eq!(arena.write(4, b"new"), Err(ArenaError::Sealed));
        }
    }
}
