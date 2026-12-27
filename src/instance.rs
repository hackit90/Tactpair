use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::unix::{
        fs::{FileTypeExt, OpenOptionsExt, PermissionsExt},
        net::UnixDatagram,
    },
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

pub enum Admission {
    Primary(InstanceGuard),
    Existing,
}

pub struct InstanceGuard {
    socket: UnixDatagram,
    path: PathBuf,
    _lock: File,
}

pub fn acquire(directory: &Path) -> Result<Admission> {
    fs::create_dir_all(directory).context("Create application state directory")?;
    ensure!(
        !fs::symlink_metadata(directory)?.file_type().is_symlink(),
        "Application state directory must not be a symbolic link"
    );
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    let lock_path = directory.join("instance.lock");
    if let Ok(metadata) = fs::symlink_metadata(&lock_path) {
        ensure!(
            metadata.is_file() && !metadata.file_type().is_symlink(),
            "Unsafe application lock file"
        );
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(lock_path)?;
    let path = directory.join("ctl");
    match lock.try_lock_exclusive() {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            let sender = UnixDatagram::unbound()?;
            // The owner may have acquired its lock just before binding the socket.
            for attempt in 0..10 {
                match sender.send_to(b"show", &path) {
                    Ok(_) => return Ok(Admission::Existing),
                    Err(error) if attempt == 9 => {
                        return Err(error).context("The running app could not be reopened");
                    }
                    Err(_) => thread::sleep(Duration::from_millis(20)),
                }
            }
            unreachable!();
        }
        Err(error) => return Err(error).context("Lock application instance"),
    }
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        ensure!(
            metadata.file_type().is_socket(),
            "Unsafe application control socket"
        );
        fs::remove_file(&path)?;
    }
    let socket = UnixDatagram::bind(&path)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    socket.set_nonblocking(true)?;
    Ok(Admission::Primary(InstanceGuard {
        socket,
        path,
        _lock: lock,
    }))
}

impl InstanceGuard {
    pub fn take_show_request(&self) -> Result<bool> {
        let mut show = false;
        let mut buffer = [0u8; 32];
        for _ in 0..8 {
            match self.socket.recv(&mut buffer) {
                Ok(4) if &buffer[..4] == b"show" => show = true,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
                Err(error) => return Err(error).context("Read application control request"),
            }
        }
        Ok(show)
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        // Release explicitly: a concurrent child process can briefly inherit the
        // open file description before exec and delay a close-only unlock.
        let _ = FileExt::unlock(&self._lock);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn primary(path: &Path) -> InstanceGuard {
        match acquire(path).unwrap() {
            Admission::Primary(guard) => guard,
            Admission::Existing => panic!("Expected primary instance"),
        }
    }

    #[test]
    fn second_instance_only_reopens_owner_and_drop_allows_restart() {
        let temp = tempfile::tempdir().unwrap();
        let guard = primary(temp.path());
        assert!(!guard.take_show_request().unwrap());
        assert!(matches!(acquire(temp.path()).unwrap(), Admission::Existing));
        assert!(guard.take_show_request().unwrap());
        assert!(!guard.take_show_request().unwrap());
        drop(guard);
        assert!(!primary(temp.path()).take_show_request().unwrap());
    }

    #[test]
    fn unknown_commands_are_ignored_and_ipc_permissions_are_private() {
        let temp = tempfile::tempdir().unwrap();
        let guard = primary(temp.path());
        let sender = UnixDatagram::unbound().unwrap();
        sender.send_to(b"write-device", &guard.path).unwrap();
        assert!(!guard.take_show_request().unwrap());
        for path in [
            temp.path().to_path_buf(),
            guard.path.clone(),
            temp.path().join("instance.lock"),
        ] {
            let mode = fs::metadata(path).unwrap().permissions().mode() & 0o077;
            assert_eq!(mode, 0);
        }
    }

    #[test]
    fn stale_socket_is_recovered_but_regular_file_is_not_deleted() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("ctl");
        drop(UnixDatagram::bind(&path).unwrap());
        drop(primary(temp.path()));
        fs::write(&path, b"preserve").unwrap();
        assert!(acquire(temp.path()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"preserve");
    }

    #[test]
    fn symlink_lock_is_rejected_without_touching_target() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("target");
        fs::write(&target, b"preserve").unwrap();
        std::os::unix::fs::symlink(&target, temp.path().join("instance.lock")).unwrap();
        assert!(acquire(temp.path()).is_err());
        assert_eq!(fs::read(target).unwrap(), b"preserve");
    }
}
