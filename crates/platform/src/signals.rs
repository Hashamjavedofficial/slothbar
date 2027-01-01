//! Ending programs with signals, on Linux and macOS.

use std::io;

use libc::{SIGKILL, SIGTERM};
use slothbar_core::ending::EndRefusal;
use slothbar_core::sample::ProcessKey;

use crate::os::programs::{ask_politely, is_needed, started};

/// Asks only the topmost process, which closes the others in its own order. A browser whose pages
/// get the signal first would report a crash.
pub(crate) fn ask(processes: &[ProcessKey]) -> Result<(), EndRefusal> {
    let running = running(processes)?;
    match running.first() {
        Some(first) if ask_politely(first.pid) => Ok(()),
        Some(first) => send(*first, SIGTERM),
        None => Ok(()),
    }
}

/// Ends the topmost process first, so that it does not start the others again.
pub(crate) fn force(processes: &[ProcessKey]) -> Result<(), EndRefusal> {
    let mut result = Ok(());
    for process in running(processes)? {
        // One that refuses does not protect the others.
        result = result.and(send(process, SIGKILL));
    }
    result
}

/// Those that still run, unless one of them must not be ended.
fn running(processes: &[ProcessKey]) -> Result<Vec<ProcessKey>, EndRefusal> {
    let running: Vec<_> = processes
        .iter()
        .copied()
        .filter(|process| started(process.pid) == Some(process.start))
        .collect();
    // Process 1 hides its start time from others on macOS.
    if processes.iter().any(|process| process.pid == 1)
        || running.iter().any(|process| is_needed(process.pid))
    {
        return Err(EndRefusal::Protected);
    }
    Ok(running)
}

fn send(process: ProcessKey, signal: i32) -> Result<(), EndRefusal> {
    // Zero and negative numbers would mean whole groups of processes.
    let Some(pid) = libc::pid_t::try_from(process.pid)
        .ok()
        .filter(|pid| *pid > 1)
    else {
        return Err(EndRefusal::Protected);
    };
    // The earlier ones may have taken it along, and its id could be in use again.
    if started(process.pid) != Some(process.start) {
        return Ok(());
    }
    #[expect(
        unsafe_code,
        reason = "the standard library cannot signal other programs"
    )]
    // SAFETY: the call takes two numbers and touches no memory.
    let result = unsafe { libc::kill(pid, signal) };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ESRCH) => Ok(()),
        Some(libc::EPERM) => Err(EndRefusal::Denied),
        _ => Err(EndRefusal::Failed(error.to_string())),
    }
}
