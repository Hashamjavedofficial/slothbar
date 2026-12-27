//! Waiting for a ring and for messages at the same time.

use std::time::Duration;

use windows::Win32::Foundation::{WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT,
};

use super::thread::dispatch;
use super::util::{Owned, system};
use crate::ShellError;

pub(crate) struct Bell(Owned);

/// How long only a ring ends the wait after Windows has announced a message that is not there. A
/// queue can go on reporting a window to be drawn that nobody can draw, and answering each time
/// would keep a processor busy.
const PAUSE: u32 = 50;

impl Bell {
    pub(crate) fn new() -> Result<Self, ShellError> {
        // SAFETY: an unnamed event needs no strings. It resets itself after waking one waiter.
        let event = unsafe { CreateEventW(None, false, false, None) }.map_err(system)?;
        Ok(Self(Owned(event)))
    }

    pub(crate) fn ring(&self) {
        // SAFETY: the event is open.
        if let Err(error) = unsafe { SetEvent(self.0.0) } {
            tracing::warn!(%error, "a waiting thread was not woken");
        }
    }

    /// Returns after a ring, a message or `limit`, so that the caller decides how long is left.
    pub(crate) fn wait(&self, limit: Option<Duration>) {
        // Rounded up, or the last part of a millisecond would be spent asking again and again.
        let limit = limit.map_or(INFINITE, |limit| {
            u32::try_from(limit.as_micros().div_ceil(1000))
                .map_or(INFINITE - 1, |limit| limit.min(INFINITE - 1))
        });
        // SAFETY: the event stays open during the call.
        let result = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&[self.0.0]), limit, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if result == WAIT_FAILED {
            // Never keep the processor busy with calls that fail.
            std::thread::sleep(Duration::from_millis(100));
        }
        if result.0 != WAIT_OBJECT_0.0 + 1 {
            return;
        }
        let mut message = MSG::default();
        let mut found = false;
        // SAFETY: `message` is writable, and only messages of this thread are read.
        while unsafe { PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            dispatch(&message);
            found = true;
        }
        if !found {
            // SAFETY: the event stays open during the call.
            unsafe { WaitForSingleObject(self.0.0, limit.min(PAUSE)) };
        }
    }
}
