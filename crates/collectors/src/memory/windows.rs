use std::io;
use std::time::Duration;

use slothbar_core::sample::MemoryPressure;
use slothbar_core::{Reading, Timestamp};
use slothbar_native::counters::{Counter, Query};
use slothbar_native::memory::{LowMemory, installed};
use slothbar_native::processes::ProcessList;

use super::Extra;

/// Finding the compression store means reading the whole process list.
const COMPRESSED_INTERVAL: Duration = Duration::from_secs(5);

pub(super) struct Detail {
    installed: Reading<u64>,
    cache: Option<(Query, Vec<Counter>)>,
    low_memory: Option<LowMemory>,
    processes: ProcessList,
    compressed: Reading<u64>,
    compressed_at: Option<Timestamp>,
}

impl Detail {
    pub(super) fn new() -> Self {
        Self {
            installed: Reading::from_option(installed().ok()),
            cache: open_cache().ok(),
            low_memory: LowMemory::open().ok(),
            processes: ProcessList::default(),
            compressed: Reading::pending(),
            compressed_at: None,
        }
    }

    pub(super) fn read(&mut self, now: Timestamp) -> Extra {
        let due = self
            .compressed_at
            .is_none_or(|then| now.elapsed_since(then) >= COMPRESSED_INTERVAL);
        if due {
            self.compressed_at = Some(now);
            self.compressed = compressed(&mut self.processes);
        }
        let low = self.low_memory.as_ref().and_then(|low| low.is_low().ok());
        Extra {
            installed: self.installed.clone(),
            cached: Reading::from_option(self.cache.as_mut().and_then(cached)),
            compressed: self.compressed.clone(),
            pressure: Reading::from_option(low.map(|low| {
                if low {
                    MemoryPressure::High
                } else {
                    MemoryPressure::Normal
                }
            })),
        }
    }
}

/// The lists that Task Manager adds up as "Cached": memory that holds file data and can be given
/// to programs, some of it after writing it to disk.
fn open_cache() -> io::Result<(Query, Vec<Counter>)> {
    let mut query = Query::open()?;
    let counters = [
        r"\Memory\Standby Cache Normal Priority Bytes",
        r"\Memory\Standby Cache Reserve Bytes",
        r"\Memory\Standby Cache Core Bytes",
        r"\Memory\Modified Page List Bytes",
    ]
    .into_iter()
    .map(|path| query.add(path))
    .collect::<io::Result<_>>()?;
    Ok((query, counters))
}

fn cached((query, counters): &mut (Query, Vec<Counter>)) -> Option<u64> {
    query.collect().ok()?;
    let mut total = 0.0;
    for counter in counters {
        let mut value = None;
        query.read(*counter, |_, bytes| value = Some(bytes)).ok()?;
        total += value?;
    }
    Some(total as u64)
}

/// Windows keeps compressed memory in the working set of a system process of its own.
fn compressed(processes: &mut ProcessList) -> Reading<u64> {
    if processes.refresh().is_err() {
        return Reading::unsupported();
    }
    let mut found = None;
    processes.for_each(|entry, name| {
        if name == "Memory Compression" || name == "MemCompression" {
            found = Some(entry.working_set);
        }
    });
    Reading::from_option(found)
}
