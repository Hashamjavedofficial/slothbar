use std::sync::Arc;
use std::thread;
use std::time::Duration;

use slothbar_core::sample::{ProcessKey, ProcessSample};
use slothbar_core::{CollectorError, Reading, Timestamp};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use super::rates::{Tracker, Usage};
use crate::classify;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod detail;

pub(super) struct Source {
    system: System,
    tracker: Tracker,
    previous: Option<Timestamp>,
    #[cfg(target_os = "linux")]
    detail: detail::Detail,
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        Ok(Self {
            system: System::new().map_err(|error| classify("processes", &error))?,
            tracker: Tracker::default(),
            previous: None,
            #[cfg(target_os = "linux")]
            detail: detail::Detail::default(),
        })
    }

    pub(super) fn read(
        &mut self,
        now: Timestamp,
    ) -> Result<(Vec<ProcessSample>, bool), CollectorError> {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            // Linux would list each thread as well. Its time is already part of its process.
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .without_tasks(),
        );
        let elapsed = self
            .previous
            .replace(now)
            .map(|then| now.elapsed_since(then));

        let processors = thread::available_parallelism().map_or(1, usize::from);
        let mut processes = Vec::with_capacity(self.system.processes().len());
        for process in self.system.processes().values() {
            let key = ProcessKey {
                pid: process.pid().as_u32(),
                started_at: process.start_time(),
            };
            #[cfg(target_os = "linux")]
            let disk = detail::input_output(key.pid);
            #[cfg(not(target_os = "linux"))]
            let disk = Err(Reading::unsupported());
            let (read, written) = *disk.as_ref().unwrap_or(&(0, 0));
            // `cpu_usage` would be zero for a process that had used no time before this interval,
            // however busy it is now, so take the difference here.
            let rates = self.tracker.observe(
                key,
                Usage {
                    cpu: Duration::from_millis(process.accumulated_cpu_time()),
                    read,
                    written,
                },
                elapsed,
                processors,
            );
            let (disk_read_rate, disk_write_rate) = match disk {
                Ok(_) => (rates.read, rates.written),
                Err(reason) => (reason.clone(), reason),
            };
            #[allow(unused_mut)]
            let mut sample = ProcessSample {
                key,
                parent_pid: process.parent().map(sysinfo::Pid::as_u32),
                name: Arc::from(process.name().to_string_lossy()),
                cpu: rates.cpu,
                memory: process.memory(),
                private_memory: Reading::unsupported(),
                role: Reading::unsupported(),
                threads: Reading::unsupported(),
                disk_read_rate,
                disk_write_rate,
            };
            #[cfg(target_os = "linux")]
            self.detail.fill(&mut sample);
            processes.push(sample);
        }
        self.tracker.finish();
        #[cfg(target_os = "linux")]
        self.detail.finish();
        Ok((processes, elapsed.is_some()))
    }
}
