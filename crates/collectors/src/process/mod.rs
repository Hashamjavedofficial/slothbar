use std::time::Duration;

use slothbar_core::sample::ProcessTable;
use slothbar_core::{Collector, CollectorError, Payload, Timestamp, Topic};

use crate::WARM_UP;

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod source;
#[cfg(not(any(windows, target_os = "linux")))]
#[path = "sysinfo.rs"]
mod source;
#[cfg(windows)]
#[path = "windows.rs"]
mod source;

#[cfg(target_os = "linux")]
mod ended;
mod rates;
#[cfg(any(windows, target_os = "linux"))]
mod roles;

/// Lists processes with their processor, memory and disk use.
///
/// Names come from the executable. The arguments of browsers and editors that label their
/// processes are searched for that label when such a process first appears. Nothing else of a
/// command line is kept, and no other command line is read.
#[derive(Default)]
pub struct ProcessCollector {
    source: Option<source::Source>,
    /// Whether the latest list had something to compare itself with.
    settled: bool,
}

impl Collector for ProcessCollector {
    fn topic(&self) -> Topic {
        Topic::Processes
    }

    fn collect(&mut self, now: Timestamp) -> Result<Payload, CollectorError> {
        let source = match &mut self.source {
            Some(source) => source,
            None => self.source.insert(source::Source::open()?),
        };
        let (processes, settled) = source.read(now)?;
        self.settled = settled;
        Ok(ProcessTable { processes }.into())
    }

    fn warm_up(&self) -> Option<Duration> {
        (!self.settled).then_some(WARM_UP)
    }

    /// Drops the process list, which can be several megabytes.
    fn suspend(&mut self) {
        self.source = None;
        self.settled = false;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use slothbar_core::sample::ProcessSample;
    use slothbar_core::{Clock, SystemClock};

    use super::*;

    fn sample(collector: &mut ProcessCollector, now: Timestamp) -> Arc<ProcessTable> {
        match collector.collect(now).expect("lists processes") {
            Payload::Processes(table) => table,
            other => panic!("unexpected payload {other:?}"),
        }
    }

    fn own(table: &ProcessTable) -> ProcessSample {
        let rows: Vec<_> = table
            .processes
            .iter()
            .filter(|row| row.key.pid == std::process::id())
            .collect();
        assert_eq!(rows.len(), 1);
        rows[0].clone()
    }

    #[test]
    fn finds_this_process_once_and_measures_it_from_the_second_sample() {
        let clock = SystemClock::new();
        let mut collector = ProcessCollector::default();

        // A named thread must not appear as a process.
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let thread = thread::Builder::new()
            .name("not-a-process".to_owned())
            .spawn(move || stopped.recv())
            .expect("starts a thread");

        let first = sample(&mut collector, clock.now());
        assert!(own(&first).cpu.value().is_none());
        assert!(collector.warm_up().is_some());
        // Keep one processor busy.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1100) {
            std::hint::spin_loop();
        }
        let second = sample(&mut collector, clock.now());
        assert!(collector.warm_up().is_none());
        assert!(
            second
                .processes
                .iter()
                .all(|row| &*row.name != "not-a-process")
        );
        let own = own(&second);
        assert!(own.memory > 0);
        let percent = *own.cpu.value().expect("has a value");
        let one_processor = 100.0 / thread::available_parallelism().map_or(1, usize::from) as f32;
        assert!(
            percent > one_processor * 0.3 && percent <= 100.0,
            "{percent}% with one of {one_processor}% busy"
        );
        if cfg!(any(windows, target_os = "linux")) {
            assert!(own.threads.value().is_some_and(|threads| *threads >= 2));
            let private = *own.private_memory.value().expect("has private memory");
            assert!(
                private > 0 && private <= own.memory,
                "{private} of {} bytes are private",
                own.memory
            );
            assert!(own.disk_read_rate.value().is_some());
            assert!(own.disk_write_total.value().is_some());
        }

        drop(stop);
        let _ = thread.join();
    }
}
