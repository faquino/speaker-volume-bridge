use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::Path,
};

const ERROR_SHARING_VIOLATION: i32 = 32;

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("Another process already owns machine-wide synchronization.")]
    Busy,
    #[error("Unable to open the owner lock: {0}")]
    Io(#[from] io::Error),
}

/// Held for as long as this process owns the speaker and the machine-wide
/// configuration. The file is opened without sharing, so Windows releases it
/// when the process exits, even after a crash.
pub struct OwnerLock {
    _file: File,
}

impl OwnerLock {
    pub fn acquire(path: &Path) -> Result<Self, LockError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(path)
        {
            Ok(file) => Ok(Self { _file: file }),
            Err(error) if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION) => {
                Err(LockError::Busy)
            }
            Err(error) => Err(error.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_owner_at_a_time() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private").join("owner.lock");
        let first = OwnerLock::acquire(&path).unwrap();
        assert!(matches!(OwnerLock::acquire(&path), Err(LockError::Busy)));
        drop(first);
        OwnerLock::acquire(&path).unwrap();
    }
}
