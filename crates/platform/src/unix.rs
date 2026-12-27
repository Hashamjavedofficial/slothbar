//! Shared by Linux and macOS.

use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::ShellError;
use crate::instance::{Claim, Instance};
use crate::tray::Wake;

const OPEN: &[u8] = b"open";
const OPENING: &[u8] = b"ok";
/// How long to wait for another copy that is just starting or closing.
const PATIENCE: Duration = Duration::from_secs(2);
const ATTEMPT_DELAY: Duration = Duration::from_millis(100);
const TIMEOUT: Duration = Duration::from_secs(1);

/// Writes a file so that a crash leaves either the old contents or the new ones.
pub fn replace_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = File::create(&temporary)?;
    file.write_all(contents.as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, path)
}

fn system(error: io::Error) -> ShellError {
    ShellError::System(error.to_string())
}

/// A lock decides who is the only copy, because the system releases it even after a crash. A
/// socket in the same folder carries the request to open.
pub(crate) fn claim_instance(folder: &Path, wake: Wake) -> Result<Claim, ShellError> {
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join("instance.lock"))
        .map_err(system)?;
    let socket = folder.join("instance.sock");
    let deadline = Instant::now() + PATIENCE;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(system(error)),
        }
        // A copy that is starting has no socket yet. One that is closing has none any more, or
        // does not answer, and then the lock is free soon.
        match ask_to_open(&socket) {
            Ok(()) => return Ok(Claim::AlreadyRunning),
            Err(error) if Instant::now() >= deadline => return Err(system(error)),
            Err(_) => thread::sleep(ATTEMPT_DELAY),
        }
    }
    match fs::remove_file(&socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(system(error)),
        _ => {}
    }
    let listener = UnixListener::bind(&socket).map_err(system)?;
    fs::set_permissions(&socket, Permissions::from_mode(0o600)).map_err(system)?;
    let requested = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(AtomicBool::new(false));
    let worker = thread::Builder::new()
        .name("instance".to_owned())
        .spawn({
            let (requested, stopped) = (Arc::clone(&requested), Arc::clone(&stopped));
            move || {
                for stream in listener.incoming() {
                    if stopped.load(Ordering::Acquire) {
                        break;
                    }
                    if stream.is_ok_and(|stream| asks_to_open(&stream)) {
                        requested.store(true, Ordering::Release);
                        wake();
                    }
                }
            }
        })
        .map_err(system)?;
    Ok(Claim::Only(Box::new(OnlyCopy {
        requested,
        stopped,
        socket,
        worker: Some(worker),
        _lock: lock,
    })))
}

/// Succeeds only if the other copy answers.
fn ask_to_open(socket: &Path) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.write_all(OPEN)?;
    stream.read_exact(&mut [0; OPENING.len()])
}

fn asks_to_open(mut stream: &UnixStream) -> bool {
    let mut message = [0; OPEN.len()];
    stream.set_read_timeout(Some(TIMEOUT)).is_ok()
        && stream.read_exact(&mut message).is_ok()
        && message == OPEN
        && stream.write_all(OPENING).is_ok()
}

struct OnlyCopy {
    requested: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    socket: PathBuf,
    worker: Option<JoinHandle<()>>,
    _lock: File,
}

impl Instance for OnlyCopy {
    fn open_requested(&mut self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
    }
}

impl Drop for OnlyCopy {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        // Connecting ends the worker's wait. If the socket is gone, the worker ends with the
        // process.
        if UnixStream::connect(&self.socket).is_ok()
            && let Some(worker) = self.worker.take()
        {
            let _ = worker.join();
        }
        let _ = fs::remove_file(&self.socket);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_second_copy_asks_the_first_to_open() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let (sender, woken) = channel();
        let wake: Wake = Arc::new(move || {
            let _ = sender.send(());
        });
        let claim = || claim_instance(folder.path(), Arc::clone(&wake)).expect("claims");

        let Claim::Only(mut first) = claim() else {
            panic!("the first copy is the only one")
        };
        assert!(!first.open_requested());
        assert!(matches!(claim(), Claim::AlreadyRunning));
        woken
            .recv_timeout(Duration::from_secs(10))
            .expect("the first copy wakes up");
        assert!(first.open_requested());
        assert!(!first.open_requested());

        drop(first);
        assert!(matches!(claim(), Claim::Only(_)));
    }

    #[test]
    fn a_copy_that_is_just_closing_does_not_block_the_next_start() {
        let folder = tempfile::tempdir().expect("creates a folder");
        // A closing copy removes its socket first and lets go of the lock a moment later.
        let lock = File::create(folder.path().join("instance.lock")).expect("creates the lock");
        lock.lock().expect("locks");
        let closing = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            drop(lock);
        });

        let claim = claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        closing.join().expect("closes");
        assert!(matches!(claim, Claim::Only(_)));
    }

    #[test]
    fn a_request_that_a_closing_copy_ignores_is_not_lost() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let lock = File::create(folder.path().join("instance.lock")).expect("creates the lock");
        lock.lock().expect("locks");
        let listener = UnixListener::bind(folder.path().join("instance.sock")).expect("binds");
        let closing = thread::spawn(move || {
            drop(listener.accept().expect("is asked to open"));
            drop((listener, lock));
        });

        let claim = claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        closing.join().expect("closes");
        assert!(matches!(claim, Claim::Only(_)));
    }

    #[test]
    fn a_socket_left_by_a_crash_does_not_block_the_next_start() {
        let folder = tempfile::tempdir().expect("creates a folder");
        drop(UnixListener::bind(folder.path().join("instance.sock")).expect("binds"));
        let claim = claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        assert!(matches!(claim, Claim::Only(_)));
    }
}
