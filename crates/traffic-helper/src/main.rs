//! Counts bytes per process with administrator rights. SlothBar starts it, with a Windows prompt,
//! only while a view shows the traffic of each application.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    match windows::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("This helper is only needed on Windows.");
    ExitCode::FAILURE
}

#[cfg(windows)]
mod windows {
    use std::collections::HashMap;
    use std::io::{self, Write};
    use std::mem;
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::Instant;

    use slothbar_native::{pipe, trace::NetworkTrace};
    use slothbar_traffic_helper::{Bytes, INTERVAL, Message, Traffic, pipe_path, transfer};

    type Counts = HashMap<u32, Bytes>;

    pub(super) fn run() -> io::Result<()> {
        let mut arguments = std::env::args().skip(1);
        let path = arguments
            .next()
            .filter(|_| arguments.next().is_none())
            .and_then(|identifier| pipe_path(&identifier))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut output = pipe::connect(&path)?;
        let result = report(&mut output);
        if let Err(error) = &result
            && error.kind() != io::ErrorKind::BrokenPipe
        {
            let code = error.raw_os_error().unwrap_or_default().cast_unsigned();
            output.write_all(&Message::Failed(code).encode())?;
        }
        result
    }

    /// Reports until the other side closes the pipe. Dropping the trace ends it in Windows too.
    fn report(output: &mut impl Write) -> io::Result<()> {
        let counts = Arc::new(Mutex::new(Counts::new()));
        let counter = Arc::clone(&counts);
        let trace = NetworkTrace::start(move |event, data| {
            if let Some((pid, bytes)) = transfer(event, data) {
                let mut counts = counter.lock().unwrap_or_else(PoisonError::into_inner);
                counts.entry(pid).or_default().add(bytes);
            }
        })?;
        let mut since = Instant::now();
        let mut lost = 0;
        loop {
            thread::sleep(INTERVAL);
            let processes = mem::take(&mut *counts.lock().unwrap_or_else(PoisonError::into_inner));
            let now = Instant::now();
            let lost_before = mem::replace(&mut lost, trace.lost_events()?);
            let traffic = Traffic {
                elapsed: now - mem::replace(&mut since, now),
                lost_events: lost.saturating_sub(lost_before),
                processes: processes.into_iter().collect(),
            };
            output.write_all(&Message::Traffic(traffic).encode())?;
        }
    }
}
