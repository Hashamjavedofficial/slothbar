//! What one process has used so far, and what it holds right now.

use std::io;

use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// A reading of one process. `None` means that this system does not tell.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Usage {
    /// Processor time so far, in seconds, over all logical processors.
    pub cpu_seconds: f64,
    /// Physical memory in use, including what is shared with other processes.
    pub resident: u64,
    /// Physical memory that only this process uses. Starting another copy of the program lowers it,
    /// because both then share the code.
    pub private: Option<u64>,
    /// Memory that belongs to no file: heaps, stacks and buffers. Program code is not in it.
    pub anonymous: Option<u64>,
    /// The highest resident memory so far.
    pub peak_resident: Option<u64>,
    /// Threads.
    pub threads: Option<u64>,
    /// Open handles on Windows, open files elsewhere.
    pub handles: Option<u64>,
    /// How often its running threads went to sleep and woke up again.
    pub wakeups: Option<u64>,
    /// Bytes written to disk so far. On Windows this includes writes to anything else.
    pub written: Option<u64>,
}

impl Usage {
    /// The best figure for memory that would be freed if the process ended.
    pub fn own(&self) -> u64 {
        self.anonymous.or(self.private).unwrap_or(self.resident)
    }
}

/// Reads processes again and again.
pub struct Reader {
    system: System,
    #[cfg(windows)]
    list: slothbar_native::processes::ProcessList,
}

impl Reader {
    pub fn new() -> Result<Self, sysinfo::Error> {
        Ok(Self {
            system: System::new()?,
            #[cfg(windows)]
            list: Default::default(),
        })
    }

    /// Reads the process with this id.
    pub fn read(&mut self, pid: u32) -> io::Result<Usage> {
        let key = Pid::from_u32(pid);
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[key]),
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_disk_usage(),
        );
        let process = self
            .system
            .process(key)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "the process has ended"))?;
        let mut usage = Usage {
            cpu_seconds: process.accumulated_cpu_time() as f64 / 1000.0,
            resident: process.memory(),
            handles: process.open_files().map(|count| count as u64),
            written: Some(process.disk_usage().total_written_bytes),
            ..Usage::default()
        };
        self.add_details(pid, &mut usage)?;
        Ok(usage)
    }

    #[cfg(target_os = "linux")]
    #[expect(clippy::unused_self, reason = "other systems keep state here")]
    fn add_details(&mut self, pid: u32, usage: &mut Usage) -> io::Result<()> {
        use std::fs::{read_dir, read_to_string};

        let folder = format!("/proc/{pid}");
        let memory = read_to_string(format!("{folder}/smaps_rollup"))?;
        let kilobytes = |name| field(&memory, name).map(|value| value * 1024);
        usage.resident = kilobytes("Rss").unwrap_or(usage.resident);
        usage.private = kilobytes("Private_Clean")
            .zip(kilobytes("Private_Dirty"))
            .map(|(clean, dirty)| clean + dirty);
        usage.anonymous = kilobytes("Anonymous");
        let status = read_to_string(format!("{folder}/status"))?;
        usage.peak_resident = field(&status, "VmHWM").map(|value| value * 1024);
        usage.threads = field(&status, "Threads");
        let mut wakeups = 0;
        for task in read_dir(format!("{folder}/task"))? {
            // A thread can end while the folder is read.
            if let Ok(status) = read_to_string(task?.path().join("status")) {
                wakeups += field(&status, "voluntary_ctxt_switches").unwrap_or(0);
            }
        }
        usage.wakeups = Some(wakeups);
        Ok(())
    }

    #[cfg(windows)]
    fn add_details(&mut self, pid: u32, usage: &mut Usage) -> io::Result<()> {
        self.list.refresh()?;
        self.list.for_each(|entry, _| {
            if entry.pid == pid {
                usage.cpu_seconds = entry.cpu_time as f64 / 1e7;
                usage.resident = entry.working_set;
                usage.private = Some(entry.private_working_set);
                usage.threads = Some(u64::from(entry.threads));
                usage.written = Some(entry.written_bytes);
            }
        });
        Ok(())
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    #[expect(clippy::unnecessary_wraps, reason = "other systems can fail here")]
    #[expect(clippy::unused_self, reason = "other systems keep state here")]
    fn add_details(&mut self, _: u32, _: &mut Usage) -> io::Result<()> {
        Ok(())
    }
}

/// The number after `name:` in a `/proc` file.
#[cfg(target_os = "linux")]
fn field(text: &str, name: &str) -> Option<u64> {
    text.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_itself() {
        let mut reader = Reader::new().expect("reads the system");
        let before = reader.read(std::process::id()).expect("reads itself");
        assert!(before.resident > 1024 * 1024);
        let data = std::hint::black_box(vec![1_u8; 32 * 1024 * 1024]);
        let after = reader.read(std::process::id()).expect("reads itself");
        assert!(after.resident >= before.resident + 30 * 1024 * 1024);
        assert!(after.cpu_seconds >= before.cpu_seconds);
        drop(data);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_field_is_matched_by_its_whole_name() {
        let text = "nonvoluntary_ctxt_switches:\t7\nvoluntary_ctxt_switches:\t5\nThreads:\t3\n";
        assert_eq!(field(text, "voluntary_ctxt_switches"), Some(5));
        assert_eq!(field(text, "Threads"), Some(3));
        assert_eq!(field(text, "Thread"), None);
    }
}
