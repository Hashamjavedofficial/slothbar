//! One running copy per user and data folder.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
    WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{PCWSTR, w};

use super::util::{Owned, system, wide};
use crate::ShellError;
use crate::instance::{Claim, Instance};
use crate::tray::Wake;

struct Running {
    requested: Arc<AtomicBool>,
    stop: Arc<Owned>,
    waiter: Option<JoinHandle<()>>,
    /// Tells the other copy that this one opens its window.
    answer: Owned,
    // Closing the mutex lets another copy start.
    _mutex: Owned,
    // Tells the installer that a copy is running, whatever its data folder is.
    _mark: Option<Owned>,
}

/// The installer looks for this name. Keep the two the same.
const MARK: PCWSTR = w!(r"Local\SlothBar.Instance");

/// How long another copy may take to answer. Closing can take two seconds, and the window cannot
/// answer while it draws.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long to wait for an answer before looking again whether the other copy is still there.
const ATTEMPT_MILLIS: u32 = 100;

pub(super) fn claim(data_directory: &Path, wake: Wake) -> Result<Claim, ShellError> {
    let name = name(data_directory);
    let mutex_name = wide(format!("{name}-running"));
    // Both reset themselves after waking one waiter.
    let open = Arc::new(event(&format!("{name}-open"))?);
    let answer = event(&format!("{name}-answer"))?;
    let deadline = Instant::now() + PATIENCE;
    let mutex = loop {
        // SAFETY: the name is a terminated string that outlives the call. `GetLastError` directly
        // follows the call it belongs to.
        let (mutex, existed) = unsafe {
            let mutex = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())).map_err(system)?;
            (Owned(mutex), GetLastError() == ERROR_ALREADY_EXISTS)
        };
        if !existed {
            break mutex;
        }
        // Held any longer, it would look like a running copy to others.
        drop(mutex);
        // SAFETY: both events are open. The user has just started this copy, so it may pass on the
        // right to come to the front.
        let answered = unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(open.0).map_err(system)?;
            WaitForSingleObject(answer.0, ATTEMPT_MILLIS) == WAIT_OBJECT_0
        };
        if answered {
            return Ok(Claim::AlreadyRunning);
        }
        // A copy that is closing never answers, and its mutex is gone soon.
        if Instant::now() >= deadline {
            // Two copies would record the same traffic twice.
            tracing::warn!("SlothBar is running and did not answer");
            return Ok(Claim::AlreadyRunning);
        }
    };
    // Requests that the last copy did not take. Whoever sent them asks again, or is this copy.
    // SAFETY: both events are open.
    unsafe {
        ResetEvent(open.0).map_err(system)?;
        ResetEvent(answer.0).map_err(system)?;
    }

    // SAFETY: the name is a constant. Only the installer needs the mark, so it may fail.
    let mark = unsafe { CreateMutexW(None, false, MARK) }.ok().map(Owned);
    // SAFETY: an unnamed event needs no strings.
    let stop = Arc::new(Owned(
        unsafe { CreateEventW(None, true, false, None) }.map_err(system)?,
    ));
    let requested = Arc::new(AtomicBool::new(false));
    let waiter = std::thread::Builder::new()
        .name("instance".to_owned())
        .stack_size(64 * 1024)
        .spawn({
            let (requested, stop) = (Arc::clone(&requested), Arc::clone(&stop));
            move || {
                let handles = [open.0, stop.0];
                // SAFETY: both events stay open, because this thread holds them.
                while unsafe { WaitForMultipleObjects(&handles, false, INFINITE) } == WAIT_OBJECT_0
                {
                    requested.store(true, Ordering::Release);
                    wake();
                }
            }
        })
        .map_err(system)?;
    Ok(Claim::Only(Box::new(Running {
        requested,
        stop,
        waiter: Some(waiter),
        answer,
        _mutex: mutex,
        _mark: mark,
    })))
}

fn event(name: &str) -> Result<Owned, ShellError> {
    let name = wide(name);
    // SAFETY: the name is a terminated string that outlives the call.
    let event = unsafe { CreateEventW(None, false, false, PCWSTR(name.as_ptr())) };
    event.map(Owned).map_err(system)
}

impl Instance for Running {
    fn open_requested(&mut self) -> bool {
        let requested = self.requested.swap(false, Ordering::AcqRel);
        if requested {
            // Only here is it certain that the application still acts on requests.
            // SAFETY: the event is open.
            if let Err(error) = unsafe { SetEvent(self.answer.0) } {
                tracing::warn!(%error, "the other copy got no answer");
            }
        }
        requested
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        // SAFETY: the event is open.
        let stopped = unsafe { SetEvent(self.stop.0) };
        if stopped.is_ok()
            && let Some(waiter) = self.waiter.take()
        {
            let _ = waiter.join();
        }
    }
}

/// A name for this folder within the user's session. It holds a hash, because kernel object names
/// are visible to other programs and a path can contain the user's name.
fn name(directory: &Path) -> String {
    let path = directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_owned());
    // FNV-1a. Two versions of SlothBar must agree, which the standard hasher does not promise.
    let hash = path
        .to_string_lossy()
        .to_lowercase()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("Local\\SlothBar-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::thread;

    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("slothbar-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("creates a folder");
        folder
    }

    fn only(claim: Claim) -> Box<dyn Instance> {
        match claim {
            Claim::Only(instance) => instance,
            Claim::AlreadyRunning => panic!("no other copy is running"),
        }
    }

    fn quiet_claim(folder: &Path) -> Claim {
        claim(folder, Arc::new(|| {})).expect("claims")
    }

    #[test]
    fn a_second_copy_asks_the_first_to_open_and_a_later_one_can_start() {
        let folder = folder("second");
        let mut first = only(quiet_claim(&folder));
        assert!(!first.open_requested());

        let started = Instant::now();
        let second = thread::spawn({
            let folder = folder.clone();
            move || matches!(quiet_claim(&folder), Claim::AlreadyRunning)
        });
        while !first.open_requested() {
            assert!(started.elapsed() < PATIENCE, "the request did not arrive");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(second.join().expect("claims"));
        assert!(started.elapsed() < PATIENCE, "the answer did not arrive");

        drop(first);
        drop(only(quiet_claim(&folder)));
        let _ = std::fs::remove_dir(&folder);
    }

    #[test]
    fn a_start_while_the_last_copy_is_closing_is_not_lost() {
        let folder = folder("closing");
        let closing = only(quiet_claim(&folder));
        let next = thread::spawn({
            let folder = folder.clone();
            move || only(quiet_claim(&folder))
        });
        // It still listens, and nobody acts on the request any more.
        thread::sleep(Duration::from_millis(300));
        assert!(!next.is_finished());
        drop(closing);
        let mut next = next.join().expect("becomes the only copy");
        assert!(!next.open_requested(), "it asked itself to open");
        drop(next);
        let _ = std::fs::remove_dir(&folder);
    }
}
