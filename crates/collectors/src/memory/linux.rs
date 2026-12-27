use std::fs;
use std::path::{Path, PathBuf};

use slothbar_core::sample::MemoryPressure;
use slothbar_core::{Reading, Timestamp};

use super::Extra;

pub(super) struct Detail {
    proc: PathBuf,
    sys: PathBuf,
    installed: Reading<u64>,
}

impl Detail {
    pub(super) fn new() -> Self {
        Self::at(Path::new("/proc"), Path::new("/sys"))
    }

    fn at(proc: &Path, sys: &Path) -> Self {
        Self {
            proc: proc.to_owned(),
            sys: sys.to_owned(),
            installed: Reading::from_option(installed(&sys.join("devices/system/memory"))),
        }
    }

    pub(super) fn read(&mut self, _: Timestamp) -> Extra {
        let facts = fs::read_to_string(self.proc.join("meminfo")).unwrap_or_default();
        let bytes = |name: &str| {
            let rest = facts.lines().find_map(|line| line.strip_prefix(name))?;
            let kilobytes: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
            Some(kilobytes * 1024)
        };
        // "Cached" contains shared memory, which programs use and the system cannot drop.
        let cached = || {
            Some(
                (bytes("Cached:")? + bytes("Buffers:")? + bytes("SReclaimable:")?)
                    .saturating_sub(bytes("Shmem:")?),
            )
        };
        Extra {
            installed: self.installed.clone(),
            cached: Reading::from_option(cached()),
            compressed: Reading::from_option(self.compressed(bytes("Zswap:"))),
            pressure: Reading::from_option(
                fs::read_to_string(self.proc.join("pressure/memory"))
                    .ok()
                    .and_then(|text| pressure(&text)),
            ),
        }
    }

    /// Memory that zswap and zram occupy with compressed pages, or `None` if neither exists.
    fn compressed(&self, zswap: Option<u64>) -> Option<u64> {
        let zram = fs::read_dir(self.sys.join("block"))
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().as_encoded_bytes().starts_with(b"zram"))
            .filter_map(|entry| {
                let text = fs::read_to_string(entry.path().join("mm_stat")).ok()?;
                // The third number is all memory the device uses.
                text.split_whitespace().nth(2)?.parse().ok()
            })
            .reduce(|a: u64, b: u64| a + b);
        match (zswap, zram) {
            (None, None) => None,
            (zswap, zram) => Some(zswap.unwrap_or(0) + zram.unwrap_or(0)),
        }
    }
}

/// Adds up the memory blocks that are online, as `lsmem` does.
fn installed(root: &Path) -> Option<u64> {
    let size = fs::read_to_string(root.join("block_size_bytes")).ok()?;
    let size = u64::from_str_radix(size.trim(), 16).ok()?;
    let online = fs::read_dir(root)
        .ok()?
        .flatten()
        .filter(|entry| {
            entry.file_name().as_encoded_bytes().starts_with(b"memory")
                && fs::read_to_string(entry.path().join("state"))
                    .is_ok_and(|state| state.trim() == "online")
        })
        .count() as u64;
    (online > 0).then(|| online * size)
}

/// Judges Linux pressure information: the share of the last 10 seconds in which at least one
/// program ("some") or every program ("full") waited for memory.
fn pressure(text: &str) -> Option<MemoryPressure> {
    let average = |kind: &str| -> Option<f32> {
        text.lines()
            .find_map(|line| line.strip_prefix(kind))?
            .split_whitespace()
            .find_map(|field| field.strip_prefix("avg10="))?
            .parse()
            .ok()
    };
    let (some, full) = (average("some ")?, average("full ")?);
    Some(if full >= 10.0 {
        MemoryPressure::High
    } else if some >= 10.0 {
        MemoryPressure::Elevated
    } else {
        MemoryPressure::Normal
    })
}

#[cfg(test)]
mod tests {
    use slothbar_core::{Clock, ManualClock};

    use super::*;
    use crate::tests::write_files;

    #[test]
    fn reads_cache_compression_and_installed_memory() {
        let root = tempfile::tempdir().expect("creates a directory");
        write_files(
            root.path(),
            &[
                (
                    "proc/meminfo",
                    "Buffers: 100 kB\nCached: 1000 kB\nSwapCached: 7 kB\nShmem: 300 kB\n\
                     SReclaimable: 50 kB\nZswap: 20 kB\n",
                ),
                (
                    "proc/pressure/memory",
                    "some avg10=12.50 avg60=0.00 avg300=0.00 total=1\n\
                     full avg10=3.00 avg60=0.00 avg300=0.00 total=1\n",
                ),
                ("sys/devices/system/memory/block_size_bytes", "8000000\n"),
                ("sys/devices/system/memory/memory0/state", "online\n"),
                ("sys/devices/system/memory/memory1/state", "online\n"),
                ("sys/devices/system/memory/memory2/state", "offline\n"),
                ("sys/block/zram0/mm_stat", "4096 74 12288 0 12288 0 0 0 0\n"),
            ],
        );
        let extra = Detail::at(&root.path().join("proc"), &root.path().join("sys"))
            .read(ManualClock::new(0).now());
        assert_eq!(extra.cached, Reading::Available(850 * 1024));
        assert_eq!(extra.compressed, Reading::Available(20 * 1024 + 12288));
        assert_eq!(extra.installed, Reading::Available(256 << 20));
        assert_eq!(extra.pressure, Reading::Available(MemoryPressure::Elevated));
    }

    #[test]
    fn missing_facts_are_not_zero() {
        let root = tempfile::tempdir().expect("creates a directory");
        let extra = Detail::at(root.path(), root.path()).read(ManualClock::new(0).now());
        assert_eq!(extra.cached, Reading::unsupported());
        assert_eq!(extra.compressed, Reading::unsupported());
        assert_eq!(extra.installed, Reading::unsupported());
        assert_eq!(extra.pressure, Reading::unsupported());
    }

    #[test]
    fn pressure_needs_every_program_to_wait_before_it_is_high() {
        let judge = |some: f32, full: f32| {
            pressure(&format!(
                "some avg10={some} total=0\nfull avg10={full} total=0"
            ))
        };
        assert_eq!(judge(0.0, 0.0), Some(MemoryPressure::Normal));
        assert_eq!(judge(40.0, 2.0), Some(MemoryPressure::Elevated));
        assert_eq!(judge(40.0, 15.0), Some(MemoryPressure::High));
        assert_eq!(pressure("nonsense"), None);
    }
}
