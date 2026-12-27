//! How long the computer has been running and awake.
#![allow(unsafe_code, reason = "each system offers this only as a C function")]

use std::time::Duration;

use slothbar_core::Uptime;

/// Time since the computer started, with and without sleep or hibernation. `None` if the system
/// does not say.
///
/// It shows how long the computer was asleep between two moments, even if the clock was set in
/// between. It costs well under a microsecond.
#[must_use]
pub fn uptime() -> Option<Uptime> {
    system()
}

#[cfg(windows)]
fn system() -> Option<Uptime> {
    use windows::Win32::System::SystemInformation::GetTickCount64;
    use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

    let mut ticks = 0;
    // SAFETY: the function writes one u64 to a pointer that is valid for the call.
    let known = unsafe { QueryUnbiasedInterruptTime(&raw mut ticks) }.as_bool();
    // SAFETY: the function has no arguments and cannot fail.
    let total = Duration::from_millis(unsafe { GetTickCount64() });
    known.then(|| Uptime {
        // One tick is 100 nanoseconds.
        awake: Duration::from_micros(ticks / 10),
        total,
    })
}

#[cfg(unix)]
fn system() -> Option<Uptime> {
    // The clock with the same name keeps running during sleep on macOS and stops on Linux.
    #[cfg(not(target_os = "macos"))]
    const CLOCKS: [libc::clockid_t; 2] = [libc::CLOCK_MONOTONIC, libc::CLOCK_BOOTTIME];
    #[cfg(target_os = "macos")]
    const CLOCKS: [libc::clockid_t; 2] = [libc::CLOCK_UPTIME_RAW, libc::CLOCK_MONOTONIC];

    let [awake, total] = CLOCKS.map(read);
    Some(Uptime {
        awake: awake?,
        total: total?,
    })
}

#[cfg(unix)]
fn read(clock: libc::clockid_t) -> Option<Duration> {
    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the function writes one timespec to a pointer that is valid for the call.
    let status = unsafe { libc::clock_gettime(clock, &raw mut time) };
    if status != 0 {
        return None;
    }
    let seconds = u64::try_from(time.tv_sec).ok()?;
    let nanos = u32::try_from(time.tv_nsec).ok()?;
    Some(Duration::new(seconds, nanos))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_advance_with_real_time() {
        let before = uptime().expect("is supported");
        std::thread::sleep(Duration::from_millis(50));
        let after = uptime().expect("is supported");
        for passed in [after.awake - before.awake, after.total - before.total] {
            assert!(passed >= Duration::from_millis(30), "{passed:?}");
            assert!(passed < Duration::from_secs(30), "{passed:?}");
        }
    }
}
