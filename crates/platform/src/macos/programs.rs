//! What ending a program needs to know on macOS.

use std::mem::size_of;

use objc2_app_kit::NSRunningApplication;

pub(crate) use crate::signals::{ask, force};

/// Without these the session ends or the desktop disappears. A star stands for any ending.
pub(crate) const NEEDED: &[&str] = &[
    "kernel_task",
    "launchd",
    "launchservicesd",
    "windowserver",
    "windowmanager",
    "loginwindow",
    "finder",
    "dock",
    "systemuiserver",
    "controlcenter",
    "opendirectoryd",
    "securityd",
    "tccd",
    "cfprefsd",
    "coreservicesd",
];

/// When a process started, in seconds since the Unix epoch.
pub(crate) fn started(pid: u32) -> Option<u64> {
    info(pid).map(|info| info.pbi_start_tvsec)
}

pub(crate) fn is_needed(pid: u32) -> bool {
    let Some(info) = info(pid) else {
        return false;
    };
    // The first field is longer, and empty for some processes of the system.
    let name = [&info.pbi_name[..], &info.pbi_comm[..]]
        .into_iter()
        .map(|name| {
            let bytes: Vec<u8> = name
                .iter()
                .take_while(|byte| **byte != 0)
                .map(|byte| byte.cast_unsigned())
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        })
        .find(|name| !name.is_empty());
    name.is_some_and(|name| crate::programs::is_needed(&name))
}

/// Asks an application as its menu does, so that it can show a question. Returns whether it is an
/// application and took the request.
pub(crate) fn ask_politely(pid: u32) -> bool {
    pid.try_into()
        .ok()
        .and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
        .is_some_and(|application| application.terminate())
}

fn info(pid: u32) -> Option<libc::proc_bsdinfo> {
    let size = i32::try_from(size_of::<libc::proc_bsdinfo>()).ok()?;
    // SAFETY: every field is a number or an array of numbers, for which zero is valid.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    // SAFETY: the buffer is as long as the size says and outlives the call.
    let written = unsafe {
        libc::proc_pidinfo(
            pid.try_into().ok()?,
            libc::PROC_PIDTBSDINFO,
            0,
            (&raw mut info).cast(),
            size,
        )
    };
    (written == size).then_some(info)
}
