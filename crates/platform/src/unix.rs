//! Shared by Linux and macOS.

use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::Signals;
use signal_hook::low_level::emulate_default_handler;

use crate::ShellError;
use crate::instance::{Claim, Instance};
use crate::tray::Wake;

const OPEN: &[u8] = b"open";
const OPENING: &[u8] = b"ok";
/// How long to wait for another copy that is just starting or closing. Closing can take two seconds,
/// and the window cannot answer while it draws.
const PATIENCE: Duration = Duration::from_secs(5);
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

/// Calls `wake` and sets `requested` when the system or a terminal asks the program to end.
pub(crate) fn watch_end(requested: Arc<AtomicBool>, wake: Wake) -> Result<(), ShellError> {
    let mut signals = Signals::new([SIGTERM, SIGINT]).map_err(system)?;
    thread::Builder::new()
        .name("signals".to_owned())
        .spawn(move || {
            for signal in signals.forever() {
                if requested.swap(true, Ordering::AcqRel) {
                    // Asked twice, so the program may be stuck.
                    let _ = emulate_default_handler(signal);
                }
                wake();
            }
        })
        .map(|_| ())
        .map_err(system)
}

/// The longest path that a socket can have on every system, less some room.
const LONGEST_SOCKET_PATH: usize = 100;

/// The socket is in the data folder. If its path is too long for that, it is in the folder that
/// the system gives this user for the session.
fn socket_path(folder: &Path, session_folder: Option<PathBuf>) -> PathBuf {
    let path = folder.join("instance.sock");
    if path.as_os_str().len() <= LONGEST_SOCKET_PATH {
        return path;
    }
    let folder = folder.canonicalize().unwrap_or_else(|_| folder.to_owned());
    // FNV-1a. Two versions of SlothBar must agree, which the standard hasher does not promise.
    let hash = folder
        .as_os_str()
        .as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
        });
    session_folder.map_or(path, |session| {
        session.join(format!("slothbar-{hash:016x}.sock"))
    })
}

/// A folder that only this user can use. Other temporary folders are open to everyone, and another
/// user could wait there for the request.
fn session_folder() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        return Some(std::env::temp_dir());
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// A lock decides who is the only copy, because the system releases it even after a crash. A
/// socket carries the request to open. Without a working socket there is still only one copy, but
/// starting SlothBar again cannot open its window.
pub(crate) fn claim_instance(folder: &Path, wake: Wake) -> Result<Claim, ShellError> {
    claim_with(folder, socket_path(folder, session_folder()), wake)
}

fn claim_with(folder: &Path, socket: PathBuf, wake: Wake) -> Result<Claim, ShellError> {
    let lock = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join("instance.lock"))
        .map_err(system)?;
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
            Err(error) if Instant::now() >= deadline => {
                // Two copies would record the same traffic twice.
                tracing::warn!(%error, "SlothBar is running and could not be asked to open");
                return Ok(Claim::AlreadyRunning);
            }
            Err(_) => thread::sleep(ATTEMPT_DELAY),
        }
    }
    let requests = Requests::default();
    let stopped = Arc::new(AtomicBool::new(false));
    let worker = listen(&socket, &requests, &stopped, wake)
        .map_err(|error| tracing::warn!(%error, "starting SlothBar again cannot open its window"))
        .ok();
    Ok(Claim::Only(Box::new(OnlyCopy {
        requests,
        stopped,
        socket,
        worker,
        _lock: lock,
    })))
}

/// Copies that asked to open and wait for an answer.
type Requests = Arc<Mutex<Vec<UnixStream>>>;

fn listen(
    socket: &Path,
    requests: &Requests,
    stopped: &Arc<AtomicBool>,
    wake: Wake,
) -> io::Result<JoinHandle<()>> {
    match fs::remove_file(socket) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    fs::set_permissions(socket, Permissions::from_mode(0o600))?;
    thread::Builder::new().name("instance".to_owned()).spawn({
        let (requests, stopped) = (Arc::clone(requests), Arc::clone(stopped));
        move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = stream
                    && asks_to_open(&stream)
                {
                    requests
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(stream);
                    wake();
                }
            }
        }
    })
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
}

struct OnlyCopy {
    requests: Requests,
    stopped: Arc<AtomicBool>,
    socket: PathBuf,
    worker: Option<JoinHandle<()>>,
    _lock: File,
}

impl Instance for OnlyCopy {
    fn open_requested(&mut self) -> bool {
        let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        let requested = !requests.is_empty();
        for mut stream in requests.drain(..) {
            // Only here is it certain that the application still acts on requests. The other copy
            // ends once it reads this. If it has given up waiting, it asks again.
            let _ = stream.write_all(OPENING);
        }
        requested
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

    /// Starts a second copy, and answers it as the running application does.
    fn second_copy_is_answered(folder: &Path, socket: &Path) {
        let (sender, woken) = channel();
        let wake: Wake = Arc::new(move || {
            let _ = sender.send(());
        });
        let claim = |wake| claim_with(folder, socket.to_owned(), wake).expect("claims");
        let Claim::Only(mut first) = claim(wake) else {
            panic!("the first copy is the only one")
        };
        assert!(!first.open_requested());
        let started = Instant::now();
        thread::scope(|scope| {
            let second = scope.spawn(|| matches!(claim(Arc::new(|| {})), Claim::AlreadyRunning));
            woken
                .recv_timeout(Duration::from_secs(10))
                .expect("the first copy wakes up");
            assert!(first.open_requested());
            assert!(second.join().expect("claims"));
        });
        assert!(started.elapsed() < PATIENCE, "the answer did not arrive");
        assert!(!first.open_requested());
    }

    #[test]
    fn a_second_copy_asks_the_first_to_open() {
        let folder = tempfile::tempdir().expect("creates a folder");
        second_copy_is_answered(folder.path(), &folder.path().join("instance.sock"));
        let next = claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        assert!(matches!(next, Claim::Only(_)));
    }

    #[test]
    fn a_start_while_the_last_copy_still_saves_is_not_lost() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let claim = || claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        let closing = claim();
        thread::scope(|scope| {
            let next = scope.spawn(|| matches!(claim(), Claim::Only(_)));
            // Its socket is still there, but nobody acts on the request any more.
            thread::sleep(Duration::from_millis(300));
            assert!(!next.is_finished());
            drop(closing);
            assert!(next.join().expect("claims"), "nothing would be running");
        });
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
    fn a_long_path_still_allows_only_one_copy() {
        let folder = tempfile::tempdir().expect("creates a folder");
        let long = folder.path().join("d".repeat(120));
        fs::create_dir(&long).expect("creates the long folder");
        let session = Some(folder.path().to_owned());
        let claim = |socket| claim_with(&long, socket, Arc::new(|| {})).expect("claims");

        // Without a short place for the socket, the second copy still does not run.
        let first = claim(socket_path(&long, None));
        assert!(matches!(first, Claim::Only(_)));
        assert!(matches!(
            claim(socket_path(&long, None)),
            Claim::AlreadyRunning
        ));
        drop(first);

        second_copy_is_answered(&long, &socket_path(&long, session));
    }

    #[test]
    fn a_request_to_end_reaches_the_program() {
        let (sender, woken) = channel();
        let requested = Arc::new(AtomicBool::new(false));
        let wake: Wake = Arc::new(move || {
            let _ = sender.send(());
        });
        watch_end(Arc::clone(&requested), wake).expect("listens");
        assert!(!requested.load(Ordering::Acquire));
        signal_hook::low_level::raise(SIGTERM).expect("raises");
        woken
            .recv_timeout(Duration::from_secs(10))
            .expect("the program wakes up");
        assert!(requested.load(Ordering::Acquire));
    }

    #[test]
    fn a_socket_left_by_a_crash_does_not_block_the_next_start() {
        let folder = tempfile::tempdir().expect("creates a folder");
        drop(UnixListener::bind(folder.path().join("instance.sock")).expect("binds"));
        let claim = claim_instance(folder.path(), Arc::new(|| {})).expect("claims");
        assert!(matches!(claim, Claim::Only(_)));
    }
}
