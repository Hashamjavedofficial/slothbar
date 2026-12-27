//! One running copy per user and data folder.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{PCWSTR, w};

use super::util::{system, wide};
use crate::ShellError;
use crate::instance::{Claim, Instance};
use crate::tray::Wake;

/// A kernel object that is closed when dropped.
struct Owned(HANDLE);

// SAFETY: kernel handles belong to the process, not to a thread.
unsafe impl Send for Owned {}
// SAFETY: as above, and the kernel synchronizes every use.
unsafe impl Sync for Owned {}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the handle is open and nothing else closes it.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

struct Running {
    requested: Arc<AtomicBool>,
    stop: Arc<Owned>,
    waiter: Option<JoinHandle<()>>,
    // Closing the mutex lets another copy start.
    _mutex: Owned,
    // Tells the installer that a copy is running, whatever its data folder is.
    _mark: Option<Owned>,
}

/// The installer looks for this name. Keep the two the same.
const MARK: PCWSTR = w!(r"Local\SlothBar.Instance");

pub(super) fn claim(data_directory: &Path, wake: Wake) -> Result<Claim, ShellError> {
    let name = name(data_directory);
    let mutex_name = wide(format!("{name}-running"));
    let event_name = wide(format!("{name}-open"));
    // SAFETY: the names are terminated strings that outlive the calls. `GetLastError` directly
    // follows the call it belongs to.
    let (mutex, existed) = unsafe {
        let mutex = CreateMutexW(None, false, PCWSTR(mutex_name.as_ptr())).map_err(system)?;
        (Owned(mutex), GetLastError() == ERROR_ALREADY_EXISTS)
    };
    // Whichever copy comes first creates the event, so a request is never lost.
    // SAFETY: as above. The event resets itself after waking one waiter.
    let open = Arc::new(Owned(
        unsafe { CreateEventW(None, false, false, PCWSTR(event_name.as_ptr())) }.map_err(system)?,
    ));
    if existed {
        // SAFETY: the event is open. The user has just started this copy, so it may pass on the
        // right to come to the front.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            SetEvent(open.0).map_err(system)?;
        }
        return Ok(Claim::AlreadyRunning);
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
        _mutex: mutex,
        _mark: mark,
    })))
}

impl Instance for Running {
    fn open_requested(&mut self) -> bool {
        self.requested.swap(false, Ordering::AcqRel)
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
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn a_second_copy_asks_the_first_to_open_and_a_later_one_can_start() {
        let directory = std::env::temp_dir().join(format!("slothbar-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("creates a folder");
        let wake: Wake = Arc::new(|| {});
        let Ok(Claim::Only(mut first)) = claim(&directory, Arc::clone(&wake)) else {
            panic!("the first copy must start");
        };
        assert!(!first.open_requested());
        assert!(matches!(
            claim(&directory, Arc::clone(&wake)),
            Ok(Claim::AlreadyRunning)
        ));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !first.open_requested() {
            assert!(Instant::now() < deadline, "the request did not arrive");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(first);
        assert!(matches!(claim(&directory, wake), Ok(Claim::Only(_))));
        let _ = std::fs::remove_dir(&directory);
    }
}
