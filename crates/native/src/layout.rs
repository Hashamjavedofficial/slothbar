//! Takes apart the buffers that Windows returns. Safe, bounds-checked and tested on every system.
//!
//! Offsets are those of 64-bit Windows, the only kind SlothBar supports.
#![cfg_attr(not(windows), allow(dead_code))]

/// One process from the system process list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessEntry {
    /// Process id.
    pub pid: u32,
    /// Id of the process that started it. That process may be gone and its id reused.
    pub parent_pid: u32,
    /// Creation time in units of 100 nanoseconds since 1601, in UTC.
    pub created: u64,
    /// Processor time used so far, in units of 100 nanoseconds.
    pub cpu_time: u64,
    /// Thread count.
    pub threads: u32,
    /// Physical memory in use, including pages shared with other processes.
    pub working_set: u64,
    /// Physical memory that only this process uses.
    pub private_working_set: u64,
    /// Bytes read so far, from any kind of file or device.
    pub read_bytes: u64,
    /// Bytes written so far, to any kind of file or device.
    pub written_bytes: u64,
}

impl ProcessEntry {
    /// Creation time in seconds since the Unix epoch.
    #[must_use]
    pub const fn started_at(&self) -> u64 {
        unix_seconds(self.created)
    }
}

/// Converts 100-nanosecond units since 1601 to seconds since 1970.
const fn unix_seconds(file_time: u64) -> u64 {
    (file_time / 10_000_000).saturating_sub(11_644_473_600)
}

fn bytes<const N: usize>(buffer: &[u8], offset: usize) -> Option<[u8; N]> {
    buffer.get(offset..offset.checked_add(N)?)?.try_into().ok()
}

fn u16_at(buffer: &[u8], offset: usize) -> Option<u16> {
    bytes(buffer, offset).map(u16::from_ne_bytes)
}

fn u32_at(buffer: &[u8], offset: usize) -> Option<u32> {
    bytes(buffer, offset).map(u32::from_ne_bytes)
}

fn u64_at(buffer: &[u8], offset: usize) -> Option<u64> {
    bytes(buffer, offset).map(u64::from_ne_bytes)
}

/// Calls `each` for every `SYSTEM_PROCESS_INFORMATION` in `buffer`, with the UTF-16 image name as
/// bytes. `address` is where the buffer was when Windows filled it, because names are pointers
/// into it.
pub fn processes(buffer: &[u8], address: usize, mut each: impl FnMut(ProcessEntry, &[u8])) {
    let mut start = 0;
    while let Some((entry, name, next)) = process_at(buffer, address, start) {
        each(entry, name);
        if next == 0 {
            break;
        }
        start += next;
    }
}

fn process_at(buffer: &[u8], address: usize, start: usize) -> Option<(ProcessEntry, &[u8], usize)> {
    let entry = buffer.get(start..)?;
    let name_length = usize::from(u16_at(entry, 56)?);
    let name = usize::try_from(u64_at(entry, 64)?)
        .ok()
        .and_then(|pointer| pointer.checked_sub(address))
        .and_then(|offset| buffer.get(offset..offset.checked_add(name_length)?))
        .unwrap_or_default();
    Some((
        ProcessEntry {
            threads: u32_at(entry, 4)?,
            private_working_set: u64_at(entry, 8)?,
            created: u64_at(entry, 32)?,
            cpu_time: u64_at(entry, 40)?.saturating_add(u64_at(entry, 48)?),
            pid: u32_at(entry, 80)?,
            parent_pid: u32_at(entry, 88)?,
            working_set: u64_at(entry, 144)?,
            read_bytes: u64_at(entry, 232)?,
            written_bytes: u64_at(entry, 240)?,
        },
        name,
        u32_at(entry, 0)? as usize,
    ))
}

/// Time that one logical processor has spent since the computer started, in units of 100
/// nanoseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessorTimes {
    /// Without work.
    pub idle: u64,
    /// With and without work.
    pub total: u64,
}

/// Reads a list of `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`.
pub fn processor_times(buffer: &[u8]) -> Vec<ProcessorTimes> {
    buffer
        .as_chunks::<48>()
        .0
        .iter()
        .filter_map(|entry| {
            // The time in the kernel includes the idle time.
            let (idle, kernel, user) = (u64_at(entry, 0)?, u64_at(entry, 8)?, u64_at(entry, 16)?);
            Some(ProcessorTimes {
                idle,
                total: kernel.saturating_add(user),
            })
        })
        .collect()
}

/// Efficiency class per logical processor, in processor order, from a list of
/// `SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX` that holds only cores. A higher class is faster.
pub fn efficiency_classes(buffer: &[u8]) -> Vec<u8> {
    let mut processors = Vec::new();
    let mut start = 0;
    while let Some(core) = buffer.get(start..) {
        let (Some(size), Some(class), Some(groups)) =
            (u32_at(core, 4), core.get(9), u16_at(core, 30))
        else {
            break;
        };
        for index in 0..usize::from(groups) {
            let offset = 32 + index * 16;
            let (Some(mask), Some(group)) = (u64_at(core, offset), u16_at(core, offset + 8)) else {
                break;
            };
            processors.extend(
                (0..64_u16)
                    .filter(|bit| mask & (1 << bit) != 0)
                    .map(|bit| (group, bit, *class)),
            );
        }
        if size == 0 {
            break;
        }
        start += size as usize;
    }
    processors.sort_unstable();
    processors.into_iter().map(|(_, _, class)| class).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(buffer: &mut [u8], offset: usize, value: &[u8]) {
        buffer[offset..offset + value.len()].copy_from_slice(value);
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_ne_bytes).collect()
    }

    #[test]
    fn reads_linked_processes_and_names() {
        let address = 0x1000_0000_usize;
        let mut buffer = vec![0; 640];
        let name = utf16("chrome.exe");
        put(&mut buffer, 0, &320_u32.to_ne_bytes());
        put(&mut buffer, 4, &12_u32.to_ne_bytes());
        put(&mut buffer, 8, &100_u64.to_ne_bytes());
        put(&mut buffer, 32, &133_000_000_000_000_000_u64.to_ne_bytes());
        put(&mut buffer, 40, &30_u64.to_ne_bytes());
        put(&mut buffer, 48, &12_u64.to_ne_bytes());
        put(&mut buffer, 56, &(name.len() as u16).to_ne_bytes());
        put(&mut buffer, 64, &(address as u64 + 256).to_ne_bytes());
        put(&mut buffer, 80, &4321_u64.to_ne_bytes());
        put(&mut buffer, 88, &1000_u64.to_ne_bytes());
        put(&mut buffer, 144, &250_u64.to_ne_bytes());
        put(&mut buffer, 232, &7_u64.to_ne_bytes());
        put(&mut buffer, 240, &8_u64.to_ne_bytes());
        put(&mut buffer, 256, &name);
        // The second name points outside the buffer and must be ignored, not followed.
        put(&mut buffer, 320 + 56, &20_u16.to_ne_bytes());
        put(&mut buffer, 320 + 64, &8_u64.to_ne_bytes());
        put(&mut buffer, 320 + 80, &4_u64.to_ne_bytes());

        let mut found = Vec::new();
        processes(&buffer, address, |entry, name| {
            found.push((entry, name.to_vec()));
        });
        assert_eq!(found.len(), 2);
        assert_eq!(
            found[0].0,
            ProcessEntry {
                pid: 4321,
                parent_pid: 1000,
                created: 133_000_000_000_000_000,
                cpu_time: 42,
                threads: 12,
                working_set: 250,
                private_working_set: 100,
                read_bytes: 7,
                written_bytes: 8,
            }
        );
        assert_eq!(found[0].1, name);
        assert_eq!(found[0].0.started_at(), 1_655_526_400);
        assert_eq!((found[1].0.pid, found[1].1.len()), (4, 0));
    }

    #[test]
    fn idle_time_is_part_of_kernel_time() {
        let mut buffer = vec![0; 100];
        put(&mut buffer, 0, &70_u64.to_ne_bytes());
        put(&mut buffer, 8, &80_u64.to_ne_bytes());
        put(&mut buffer, 16, &20_u64.to_ne_bytes());
        put(&mut buffer, 48 + 8, &5_u64.to_ne_bytes());
        // The last four bytes are not a whole entry.
        let times = [(70, 100), (0, 5)].map(|(idle, total)| ProcessorTimes { idle, total });
        assert_eq!(processor_times(&buffer), times);
    }

    #[test]
    fn a_truncated_list_ends_instead_of_reading_past_it() {
        let mut buffer = vec![0; 300];
        put(&mut buffer, 0, &256_u32.to_ne_bytes());
        let mut count = 0;
        processes(&buffer, 0, |_, _| count += 1);
        assert_eq!(count, 1);
        processes(&[], 0, |_, _| panic!("nothing to read"));
    }

    #[test]
    fn orders_efficiency_classes_by_group_and_bit() {
        // Two performance threads in one core, then two efficiency cores, listed out of order.
        let core = |mask: u64, group: u16, class: u8| {
            let mut core = vec![0; 48];
            put(&mut core, 4, &48_u32.to_ne_bytes());
            core[9] = class;
            put(&mut core, 30, &1_u16.to_ne_bytes());
            put(&mut core, 32, &mask.to_ne_bytes());
            put(&mut core, 40, &group.to_ne_bytes());
            core
        };
        let buffer = [core(0b0100, 0, 0), core(0b0011, 0, 1), core(0b1, 1, 0)].concat();
        assert_eq!(efficiency_classes(&buffer), [1, 1, 0, 0]);
        assert_eq!(efficiency_classes(&buffer[..60]), [0]);
    }
}
