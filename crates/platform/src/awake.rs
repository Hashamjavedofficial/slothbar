//! How long the computer has been awake.
#![allow(unsafe_code, reason = "each system offers this only as a C function")]

use std::time::Duration;

/// Time the computer has spent awake since it started, without sleep or hibernation. `None` if
/// the system does not say.
///
/// Compared with the clock on the wall, it shows how long the computer was asleep or off between
/// two moments. It costs well under a microsecond.
#[must_use]
pub fn awake_time() -> Option<Duration> {
    system()
}

#[cfg(windows)]
fn system() -> Option<Duration> {
    use windows::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

    let mut ticks = 0;
    // SAFETY: the function writes one u64 to a pointer that is valid for the call.
    unsafe { QueryUnbiasedInterruptTime(&raw mut ticks) }
        .as_bool()
        // One tick is 100 nanoseconds.
        .then(|| Duration::from_micros(ticks / 10))
}

#[cfg(unix)]
fn system() -> Option<Duration> {
    // Linux stops this clock during sleep. The macOS clock of the same name keeps running.
    #[cfg(not(target_os = "macos"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    #[cfg(target_os = "macos")]
    const CLOCK: libc::clockid_t = libc::CLOCK_UPTIME_RAW;

    let mut time = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: the function writes one timespec to a pointer that is valid for the call.
    let status = unsafe { libc::clock_gettime(CLOCK, &raw mut time) };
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
    fn it_advances_with_real_time() {
        let before = awake_time().expect("is supported");
        std::thread::sleep(Duration::from_millis(50));
        let passed = awake_time().expect("is supported") - before;
        assert!(passed >= Duration::from_millis(30), "{passed:?}");
        assert!(passed < Duration::from_secs(30), "{passed:?}");
    }
}
