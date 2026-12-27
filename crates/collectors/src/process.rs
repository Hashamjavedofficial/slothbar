use std::sync::Arc;
use std::thread;

use slothbar_core::sample::{ProcessKey, ProcessSample, ProcessTable};
use slothbar_core::{Collector, CollectorError, Payload, Reading, Timestamp, Topic};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, ThreadKind};

use crate::classify;

/// Lists processes with their processor and memory use.
///
/// Names come from the executable only. Command lines and paths are never read.
#[derive(Default)]
pub struct ProcessCollector {
    system: Option<System>,
    previous: Option<Timestamp>,
}

impl Collector for ProcessCollector {
    fn topic(&self) -> Topic {
        Topic::Processes
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let system = match &mut self.system {
            Some(system) => system,
            None => self
                .system
                .insert(System::new().map_err(|error| classify("processes", &error))?),
        };
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        // Usage is a difference, so a process needs to have existed at the previous sample.
        let previous_second = self
            .previous
            .replace(now)
            .filter(|then| now.elapsed_since(*then) >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
            .and_then(|then| u64::try_from(then.unix_millis / 1000).ok());

        // sysinfo reports 100% per busy logical processor. Scale to the whole machine so that
        // process rows and the headline value use the same denominator.
        let processors = thread::available_parallelism().map_or(1, usize::from) as f32;
        let processes = system
            .processes()
            .values()
            // Linux also lists each thread. Its time is already part of its process.
            .filter(|process| process.thread_kind() != Some(ThreadKind::Userland))
            .map(|process| {
                let started_at = process.start_time();
                let existed = previous_second.is_some_and(|second| started_at <= second);
                ProcessSample {
                    key: ProcessKey {
                        pid: process.pid().as_u32(),
                        started_at,
                    },
                    parent_pid: process.parent().map(sysinfo::Pid::as_u32),
                    name: Arc::from(process.name().to_string_lossy()),
                    cpu: if existed {
                        Reading::Available((process.cpu_usage() / processors).clamp(0.0, 100.0))
                    } else {
                        Reading::pending()
                    },
                    memory: process.memory(),
                    private_memory: Reading::unsupported(),
                    role: Reading::unsupported(),
                    threads: Reading::unsupported(),
                    disk_read_rate: Reading::unsupported(),
                    disk_write_rate: Reading::unsupported(),
                }
            })
            .collect();
        Ok(ProcessTable { processes }.into())
    }

    /// Drops the process list, which can be several megabytes.
    fn suspend(&mut self) {
        self.system = None;
        self.previous = None;
    }
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, SystemClock};

    use super::*;

    fn sample(collector: &mut ProcessCollector, now: Timestamp) -> Arc<ProcessTable> {
        match collector.collect(now).expect("lists processes") {
            Payload::Processes(table) => table,
            other => panic!("unexpected payload {other:?}"),
        }
    }

    #[test]
    fn finds_this_process_once_and_measures_it_from_the_second_sample() {
        let clock = SystemClock::new();
        let mut collector = ProcessCollector::default();
        let own = |table: &ProcessTable| {
            let rows: Vec<_> = table
                .processes
                .iter()
                .filter(|row| row.key.pid == std::process::id())
                .collect();
            assert_eq!(rows.len(), 1);
            rows[0].clone()
        };

        // A named thread must not appear as a process.
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let thread = thread::Builder::new()
            .name("not-a-process".to_owned())
            .spawn(move || stopped.recv())
            .expect("starts a thread");

        let first = sample(&mut collector, clock.now());
        assert!(own(&first).cpu.value().is_none());
        thread::sleep(std::time::Duration::from_millis(1100));
        let second = sample(&mut collector, clock.now());
        assert!(
            second
                .processes
                .iter()
                .all(|row| &*row.name != "not-a-process")
        );
        let own = own(&second);
        assert!(own.memory > 0);
        assert!(
            own.cpu
                .value()
                .is_some_and(|percent| (0.0..=100.0).contains(percent))
        );

        drop(stop);
        let _ = thread.join();
    }
}
