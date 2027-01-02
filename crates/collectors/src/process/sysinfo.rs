use std::sync::Arc;
use std::thread;
use std::time::Duration;

use slothbar_core::sample::{ProcessKey, ProcessSample};
use slothbar_core::{CollectorError, Reading, Timestamp};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use super::rates::{Tracker, Usage};
use crate::classify;

pub(super) struct Source {
    system: System,
    tracker: Tracker,
    previous: Option<Timestamp>,
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        Ok(Self {
            system: System::new().map_err(|error| classify("processes", &error))?,
            tracker: Tracker::default(),
            previous: None,
        })
    }

    pub(super) fn read(
        &mut self,
        now: Timestamp,
    ) -> Result<(Vec<ProcessSample>, bool), CollectorError> {
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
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
                start: process.start_time(),
            };
            // `cpu_usage` would be zero for a process that had used no time before this interval,
            // however busy it is now, so take the difference here.
            let usage = Usage {
                cpu: Duration::from_millis(process.accumulated_cpu_time()),
                ..Usage::default()
            };
            let rates = self.tracker.observe(key, usage, elapsed, processors);
            processes.push(ProcessSample {
                key,
                started_at: Some(process.start_time()),
                parent_pid: process.parent().map(sysinfo::Pid::as_u32),
                name: Arc::from(process.name().to_string_lossy()),
                cpu: rates.cpu,
                memory: process.memory(),
                private_memory: Reading::unsupported(),
                role: Reading::unsupported(),
                threads: Reading::unsupported(),
                disk_read_rate: Reading::unsupported(),
                disk_write_rate: Reading::unsupported(),
                disk_read_total: Reading::unsupported(),
                disk_write_total: Reading::unsupported(),
            });
        }
        self.tracker.finish();
        Ok((processes, elapsed.is_some()))
    }
}
