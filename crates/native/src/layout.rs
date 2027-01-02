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

/// How Windows describes a disk.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct DriveDescription {
    /// The maker. Often empty, or a word such as `NVMe`.
    pub vendor: String,
    /// The model.
    pub product: String,
    /// Firmware version.
    pub revision: String,
    /// Serial number.
    pub serial: String,
    /// The number Windows uses for the kind of connection.
    pub bus: u32,
}

impl std::fmt::Debug for DriveDescription {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DriveDescription")
            .field("bus", &self.bus)
            .finish_non_exhaustive()
    }
}

/// Reads a `STORAGE_DEVICE_DESCRIPTOR` and the texts behind it.
pub fn drive_description(buffer: &[u8]) -> Option<DriveDescription> {
    let text = |offset: usize| {
        // Zero, or all bits set for serial numbers, means that there is none.
        let start = usize::try_from(u32_at(buffer, offset)?).ok()?;
        let text = buffer.get(start..).filter(|_| start >= 36)?;
        let end = text
            .iter()
            .position(|byte| *byte == 0)
            .unwrap_or(text.len());
        Some(ascii(&text[..end]))
    };
    Some(DriveDescription {
        bus: u32_at(buffer, 28)?,
        vendor: text(12).unwrap_or_default(),
        product: text(16).unwrap_or_default(),
        revision: text(20).unwrap_or_default(),
        serial: text(24).unwrap_or_default(),
    })
}

/// The printable part of a text that is padded with spaces.
fn ascii(bytes: &[u8]) -> String {
    let text: String = bytes
        .iter()
        .map(|byte| char::from(*byte))
        .filter(|letter| *letter == ' ' || letter.is_ascii_graphic())
        .collect();
    text.trim().to_owned()
}

/// The answer of the disk inside a `STORAGE_PROTOCOL_DATA_DESCRIPTOR`.
pub fn protocol_data(buffer: &[u8]) -> Option<&[u8]> {
    const HEADER: usize = 8;
    let offset = usize::try_from(u32_at(buffer, HEADER + 16)?).ok()?;
    let length = usize::try_from(u32_at(buffer, HEADER + 20)?).ok()?;
    let start = HEADER.checked_add(offset.max(40))?;
    buffer
        .get(start..start.checked_add(length)?)
        .filter(|data| !data.is_empty())
}

/// The numbers of the disks in a `VOLUME_DISK_EXTENTS`.
pub fn volume_disks(buffer: &[u8]) -> Vec<u32> {
    let count = u32_at(buffer, 0).unwrap_or(0) as usize;
    let mut disks: Vec<u32> = (0..count)
        .map_while(|index| u32_at(buffer, 8 + index.checked_mul(24)?))
        .collect();
    disks.sort_unstable();
    disks.dedup();
    disks
}

/// Temperatures in degrees Celsius.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DriveTemperature {
    /// Of the first sensor.
    pub now: Option<i16>,
    /// From which the disk warns.
    pub warning: Option<i16>,
}

/// Reads a `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`.
pub fn drive_temperature(buffer: &[u8]) -> Option<DriveTemperature> {
    // Windows uses the lowest number for a value that the disk does not report.
    let degrees = |offset| {
        bytes(buffer, offset)
            .map(i16::from_ne_bytes)
            .filter(|degrees| (-60..=200).contains(degrees) && *degrees != 0)
    };
    let sensors = u16_at(buffer, 12)?;
    Some(DriveTemperature {
        now: (sensors > 0).then(|| degrees(26)).flatten(),
        warning: degrees(10),
    })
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

    #[test]
    fn reads_the_description_of_a_disk() {
        let mut buffer = vec![0; 120];
        for (offset, value) in [(16, 40_u32), (20, 70), (24, 80), (28, 17)] {
            put(&mut buffer, offset, &value.to_ne_bytes());
        }
        put(&mut buffer, 40, b"Samsung SSD 980 PRO 1TB \0");
        put(&mut buffer, 70, b"5B2QGXA7\0");
        put(&mut buffer, 80, b"  S5GXNX0T\0");
        let description = drive_description(&buffer).expect("is complete");
        assert_eq!(description.vendor, "");
        assert_eq!(description.product, "Samsung SSD 980 PRO 1TB");
        assert_eq!(description.revision, "5B2QGXA7");
        assert_eq!(description.serial, "S5GXNX0T");
        assert_eq!(description.bus, 17);
        // No serial number, and a model that points outside the buffer.
        put(&mut buffer, 24, &u32::MAX.to_ne_bytes());
        put(&mut buffer, 16, &4_000_u32.to_ne_bytes());
        let description = drive_description(&buffer).expect("is complete");
        assert_eq!((description.serial, description.product), <_>::default());
        assert_eq!(drive_description(&buffer[..20]), None);
    }

    #[test]
    fn finds_the_answer_of_a_disk() {
        let mut buffer = vec![0; 8 + 40 + 4];
        put(&mut buffer, 24, &40_u32.to_ne_bytes());
        put(&mut buffer, 28, &4_u32.to_ne_bytes());
        put(&mut buffer, 48, &[1, 2, 3, 4]);
        assert_eq!(protocol_data(&buffer), Some(&[1, 2, 3, 4][..]));
        // Nothing, more than there is, and an absurd position.
        for (offset, length) in [(40_u32, 0_u32), (40, 5), (u32::MAX, 4)] {
            put(&mut buffer, 24, &offset.to_ne_bytes());
            put(&mut buffer, 28, &length.to_ne_bytes());
            assert_eq!(protocol_data(&buffer), None);
        }
    }

    #[test]
    fn finds_the_disks_of_a_volume() {
        let mut buffer = vec![0; 8 + 2 * 24];
        put(&mut buffer, 0, &2_u32.to_ne_bytes());
        put(&mut buffer, 8, &3_u32.to_ne_bytes());
        put(&mut buffer, 32, &1_u32.to_ne_bytes());
        assert_eq!(volume_disks(&buffer), [1, 3]);
        put(&mut buffer, 0, &u32::MAX.to_ne_bytes());
        assert_eq!(volume_disks(&buffer), [1, 3], "stops at the end");
        assert!(volume_disks(&[]).is_empty());
    }

    #[test]
    fn reads_temperatures_and_leaves_out_missing_ones() {
        let mut buffer = vec![0; 40];
        put(&mut buffer, 10, &84_i16.to_ne_bytes());
        put(&mut buffer, 12, &1_u16.to_ne_bytes());
        put(&mut buffer, 26, &41_i16.to_ne_bytes());
        let heat = drive_temperature(&buffer).expect("is complete");
        assert_eq!((heat.now, heat.warning), (Some(41), Some(84)));
        put(&mut buffer, 10, &i16::MIN.to_ne_bytes());
        put(&mut buffer, 12, &0_u16.to_ne_bytes());
        assert_eq!(
            drive_temperature(&buffer),
            Some(DriveTemperature::default())
        );
    }
}
