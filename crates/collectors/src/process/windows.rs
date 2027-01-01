use std::collections::HashMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slothbar_core::sample::{ProcessKey, ProcessRole, ProcessSample};
use slothbar_core::{CollectorError, Reading, Timestamp};
use slothbar_native::apps::Process;
use slothbar_native::processes::ProcessList;
use slothbar_native::processors;

use super::rates::{Tracker, Usage};
use super::roles;

/// Reads all processes with one system call, as Task Manager does.
pub(super) struct Source {
    list: ProcessList,
    processors: usize,
    tracker: Tracker,
    /// What never changes while a process runs.
    known: HashMap<ProcessKey, Identity>,
    previous: Option<Instant>,
}

#[derive(Clone)]
struct Identity {
    name: Arc<str>,
    role: Reading<ProcessRole>,
    seen: bool,
}

impl Source {
    pub(super) fn open() -> Result<Self, CollectorError> {
        Ok(Self {
            list: ProcessList::default(),
            processors: processors::efficiency_classes()
                .ok()
                .map(|classes| classes.len())
                .filter(|count| *count > 0)
                .unwrap_or_else(|| thread::available_parallelism().map_or(1, usize::from)),
            tracker: Tracker::default(),
            known: HashMap::new(),
            previous: None,
        })
    }

    pub(super) fn read(
        &mut self,
        _: Timestamp,
    ) -> Result<(Vec<ProcessSample>, bool), CollectorError> {
        self.list
            .refresh()
            .map_err(|_| CollectorError::Failed("Could not read the process list".to_owned()))?;
        // Taken after the call, because the counters belong to the moment it returns.
        let at = Instant::now();
        let elapsed = self.previous.replace(at).map(|then| at - then);

        let (tracker, known, processors) = (&mut self.tracker, &mut self.known, self.processors);
        let mut processes = Vec::with_capacity(known.len() + 16);
        self.list.for_each(|entry, name| {
            // Process 0 stands for idle time.
            if entry.pid == 0 {
                return;
            }
            let key = ProcessKey {
                pid: entry.pid,
                start: entry.created,
            };
            let identity = known.entry(key).or_insert_with(|| Identity {
                name: Arc::from(if name.is_empty() { "System" } else { name }),
                role: role(key, name),
                seen: true,
            });
            identity.seen = true;
            let rates = tracker.observe(
                key,
                Usage {
                    cpu: Duration::from_nanos(entry.cpu_time.saturating_mul(100)),
                    read: entry.read_bytes,
                    written: entry.written_bytes,
                },
                elapsed,
                processors,
            );
            processes.push(ProcessSample {
                key,
                started_at: Some(entry.started_at()),
                parent_pid: (entry.parent_pid != 0).then_some(entry.parent_pid),
                name: Arc::clone(&identity.name),
                cpu: rates.cpu,
                memory: entry.working_set,
                private_memory: Reading::Available(entry.private_working_set),
                role: identity.role.clone(),
                threads: Reading::Available(entry.threads),
                disk_read_rate: rates.read,
                disk_write_rate: rates.written,
                disk_read_total: Reading::Available(entry.read_bytes),
                disk_write_total: Reading::Available(entry.written_bytes),
            });
        });
        self.tracker.finish();
        self.known
            .retain(|_, identity| std::mem::take(&mut identity.seen));
        Ok((processes, elapsed.is_some()))
    }
}

fn role(key: ProcessKey, name: &str) -> Reading<ProcessRole> {
    if !roles::is_known(name) {
        return Reading::unsupported();
    }
    let role = Process::open(key.pid, key.start)
        .and_then(|process| process.with_command_line(|line| roles::from_arguments(name, line)));
    Reading::from_option(role.ok().flatten())
}
