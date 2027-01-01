//! Counts bytes per process with administrator rights. SlothBar starts it, with a Windows prompt,
//! only from the user's permission until the user stops it or quits SlothBar.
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
    use std::sync::mpsc::{self, SyncSender, TrySendError};
    use std::sync::{Arc, Mutex, PoisonError};
    use std::thread;
    use std::time::{Duration, Instant};

    use slothbar_native::{pipe, trace::NetworkTrace};
    use slothbar_traffic_helper::{Bytes, INTERVAL, Message, Traffic, pipe_path, transfer};

    type Counts = HashMap<u32, Bytes>;

    /// Reports that may wait. If SlothBar hangs and reads nothing for this many seconds, the
    /// helper ends instead of keeping its rights.
    const BACKLOG: usize = 10;
    /// How long the reason for a failure may take to be read.
    const GOODBYE: Duration = Duration::from_secs(3);

    pub(super) fn run() -> io::Result<()> {
        let mut arguments = std::env::args().skip(1);
        let path = arguments
            .next()
            .filter(|_| arguments.next().is_none())
            .and_then(|identifier| pipe_path(&identifier))
            .ok_or(io::ErrorKind::InvalidInput)?;
        let mut output = pipe::connect(&path)?;
        // A write blocks while the pipe is full, so it must not hold up the end of the trace.
        let (reports, queue) = mpsc::sync_channel::<Message>(BACKLOG);
        let writer = thread::spawn(move || {
            // Flushing waits until SlothBar has read the report, so a buffer cannot hide a hang.
            queue.iter().all(|message| {
                let written = output.write_all(&message.encode());
                written.and_then(|()| output.sync_data()).is_ok()
            })
        });
        let Err(error) = measure(&reports) else {
            // SlothBar has closed the pipe or reads nothing any more.
            return Ok(());
        };
        let code = error.raw_os_error().unwrap_or_default().cast_unsigned();
        if reports.try_send(Message::Failed(code)).is_ok() {
            drop(reports);
            // If SlothBar does not read the reason, the helper ends without it.
            let deadline = Instant::now() + GOODBYE;
            while !writer.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(20));
            }
        }
        Err(error)
    }

    /// Reports until nobody reads any more. Dropping the trace ends it in Windows too.
    fn measure(reports: &SyncSender<Message>) -> io::Result<()> {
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
            match reports.try_send(Message::Traffic(traffic)) {
                Ok(()) => {}
                Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => return Ok(()),
            }
        }
    }
}
