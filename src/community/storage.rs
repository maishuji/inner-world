//! Cooperative directory serialization, not protection against arbitrary filesystem writers.

use std::os::unix::fs::MetadataExt;
use std::{
    fs, io,
    path::{Component, Path, PathBuf},
};

pub(crate) struct DirectoryLock {
    directory: fs::File,
    parent: PathBuf,
}

pub(crate) fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "expected regular targets in one existing directory",
    )
}

// Check components too: a parent alias must not silently redirect fixture access.
fn reject_symlinks(path: &Path) -> io::Result<()> {
    let mut prefix = PathBuf::new();
    for component in path.components() {
        prefix.push(component);
        match fs::symlink_metadata(&prefix) {
            Ok(metadata) if metadata.file_type().is_symlink() => return Err(invalid()),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(crate) fn create_policy_parent(path: &Path) -> io::Result<()> {
    reject_symlinks(path)?;
    fs::create_dir_all(parent(path))
}

impl DirectoryLock {
    #[cfg(test)]
    pub(crate) fn duplicate_handle(&self) -> io::Result<fs::File> {
        self.directory.try_clone()
    }

    pub(crate) fn acquire(path: &Path) -> io::Result<Self> {
        reject_symlinks(path)?;
        let parent = fs::canonicalize(parent(path))?;
        let directory = fs::File::open(&parent)?;
        if !directory.metadata()?.is_dir() {
            return Err(invalid());
        }
        directory.try_lock().map_err(|error| match error {
            fs::TryLockError::WouldBlock => io::Error::from(io::ErrorKind::WouldBlock),
            fs::TryLockError::Error(error) => error,
        })?;
        let guard = Self { directory, parent };
        guard.check(path)?;
        Ok(guard)
    }

    /// Check both canonical parent and the inode actually held by this guard.
    pub(crate) fn check(&self, path: &Path) -> io::Result<()> {
        if !matches!(path.components().next_back(), Some(Component::Normal(_))) {
            return Err(invalid());
        }
        reject_symlinks(path)?;
        let parent = fs::canonicalize(parent(path))?;
        let metadata = fs::metadata(&parent)?;
        let held = self.directory.metadata()?;
        if parent != self.parent || metadata.dev() != held.dev() || metadata.ino() != held.ino() {
            return Err(invalid());
        }
        match fs::symlink_metadata(path) {
            Ok(metadata) if !metadata.is_file() => Err(invalid()),
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn check_pair(&self, first: &Path, second: &Path) -> io::Result<()> {
        self.check(first)?;
        self.check(second)?;
        if first.file_name() == second.file_name() {
            return Err(invalid());
        }
        if let (Ok(a), Ok(b)) = (fs::metadata(first), fs::metadata(second)) {
            if a.dev() == b.dev() && a.ino() == b.ino() {
                return Err(invalid());
            }
        }
        Ok(())
    }
}

impl Drop for DirectoryLock {
    fn drop(&mut self) {
        // Closing alone leaves flock held by inherited or duplicated descriptors.
        let _ = self.directory.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_descriptor_does_not_extend_guard_lock_lifetime() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("thread.json");
        let guard = DirectoryLock::acquire(&path).unwrap();
        let duplicate = guard.directory.try_clone().unwrap();
        assert_eq!(
            DirectoryLock::acquire(&path).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(guard);
        let next = DirectoryLock::acquire(&path).unwrap();
        drop(duplicate);
        assert_eq!(
            DirectoryLock::acquire(&path).err().unwrap().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(next);
        DirectoryLock::acquire(&path).unwrap();
    }

    #[test]
    fn renamed_parent_inode_cannot_reuse_guard() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path().join("owned");
        fs::create_dir(&parent).unwrap();
        let path = parent.join("thread.json");
        let guard = DirectoryLock::acquire(&path).unwrap();
        fs::rename(&parent, root.path().join("old")).unwrap();
        fs::create_dir(&parent).unwrap();
        assert_eq!(
            guard.check(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
}
