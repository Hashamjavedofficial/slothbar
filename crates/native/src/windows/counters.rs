//! Windows performance counters.
#![allow(unsafe_code)]

use std::io;

use windows::Win32::System::Performance::{
    PDH_CSTATUS_INVALID_DATA, PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_NO_INSTANCE,
    PDH_CSTATUS_VALID_DATA, PDH_FMT, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER,
    PDH_HQUERY, PDH_INVALID_DATA, PDH_MORE_DATA, PDH_NO_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows::core::PCWSTR;

/// A set of counters that are read together.
pub struct Query {
    handle: PDH_HQUERY,
    /// Valid for as long as the query is open.
    counters: Vec<PDH_HCOUNTER>,
    buffer: Vec<u64>,
    name: String,
    samples: u64,
}

/// The place of a counter in the [`Query`] that made it.
#[derive(Clone, Copy, Debug)]
pub struct Counter(usize);

// SAFETY: the handles are not tied to a thread. `Query` is not `Sync` and reads through
// `&mut self`, so no two threads use them at once.
unsafe impl Send for Query {}

fn check(status: u32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "performance counter error {status:#010x}"
        )))
    }
}

impl Query {
    /// Opens an empty query.
    ///
    /// # Errors
    ///
    /// Returns an error if the performance counter service does not answer.
    pub fn open() -> io::Result<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null source means live data, and `handle` is writable.
        check(unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) })?;
        Ok(Self {
            handle,
            counters: Vec::new(),
            buffer: Vec::new(),
            name: String::new(),
            samples: 0,
        })
    }

    /// Adds a counter by its English path, which works in every display language. A `*` instance
    /// also finds instances that appear later.
    ///
    /// # Errors
    ///
    /// Returns an error if this computer does not have the counter.
    pub fn add(&mut self, path: &str) -> io::Result<Counter> {
        let path = super::wide(path);
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open, the path ends with a zero, and `counter` is writable.
        check(unsafe {
            PdhAddEnglishCounterW(self.handle, PCWSTR(path.as_ptr()), 0, &mut counter)
        })?;
        self.counters.push(counter);
        Ok(Counter(self.counters.len() - 1))
    }

    /// Samples every counter. Rates compare this sample with the one before it.
    ///
    /// # Errors
    ///
    /// Returns an error if no counter could be sampled for another reason than having no
    /// instances.
    pub fn collect(&mut self) -> io::Result<()> {
        // SAFETY: the query is open.
        match unsafe { PdhCollectQueryData(self.handle) } {
            PDH_NO_DATA => {}
            status => check(status)?,
        }
        self.samples += 1;
        Ok(())
    }

    /// How many samples were taken. Rates have values from the second one on.
    #[must_use]
    pub const fn samples(&self) -> u64 {
        self.samples
    }

    /// Calls `each` with every instance that has a valid value. A counter without instances has one
    /// unnamed value. An instance that is new to a rate counter has none until the next sample. Percentages can exceed 100.
    ///
    /// # Errors
    ///
    /// Returns an error if the counter cannot be read or this query has no such counter.
    pub fn read(&mut self, counter: Counter, mut each: impl FnMut(&str, f64)) -> io::Result<()> {
        // PDH_FMT_NOCAP100 from pdh.h, which the bindings lack.
        const NO_LIMIT: u32 = 0x8000;
        const FORMAT: PDH_FMT = PDH_FMT(PDH_FMT_DOUBLE.0 | NO_LIMIT);
        let Some(&handle) = self.counters.get(counter.0) else {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        };
        let mut count = 0;
        loop {
            let mut size = u32::try_from(size_of_val(&*self.buffer)).unwrap_or(u32::MAX);
            // SAFETY: the handle belongs to this query, which is open, and the buffer is writable, aligned to
            // 8 bytes and `size` bytes long. It may be empty, and then only the size is returned.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    handle,
                    FORMAT,
                    &mut size,
                    &mut count,
                    (!self.buffer.is_empty()).then(|| self.buffer.as_mut_ptr().cast()),
                )
            };
            match status {
                PDH_MORE_DATA => {
                    let needed = (size as usize).div_ceil(8);
                    if needed <= self.buffer.len() {
                        return check(status);
                    }
                    self.buffer.resize(needed + needed / 4, 0);
                }
                // No instances, or a rate with only one sample.
                PDH_NO_DATA
                | PDH_INVALID_DATA
                | PDH_CSTATUS_INVALID_DATA
                | PDH_CSTATUS_NO_INSTANCE => return Ok(()),
                _ => {
                    check(status)?;
                    break;
                }
            }
        }
        if self.buffer.is_empty() {
            return Ok(());
        }
        // SAFETY: on success Windows wrote `count` items at the start of the buffer, which is
        // aligned for them.
        let items = unsafe {
            std::slice::from_raw_parts(
                self.buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                count as usize,
            )
        };
        for item in items {
            if !matches!(
                item.FmtValue.CStatus,
                PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
            ) {
                continue;
            }
            // SAFETY: the format asked for a double. The name of an instance is a string inside
            // the buffer that ends with a zero.
            let (units, value) = unsafe {
                let units = if item.szName.is_null() {
                    &[][..]
                } else {
                    item.szName.as_wide()
                };
                (units, item.FmtValue.Anonymous.doubleValue)
            };
            if value.is_finite() {
                self.name.clear();
                self.name.extend(
                    char::decode_utf16(units.iter().copied())
                        .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER)),
                );
                each(&self.name, value);
            }
        }
        Ok(())
    }
}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: closes the query once, together with its counters.
        let _ = unsafe { PdhCloseQuery(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use std::thread;
    use std::time::Duration;

    use super::*;

    // Wine 9 does not implement counters with several instances, so these need real Windows.
    #[test]
    fn a_rate_needs_two_samples_and_covers_every_processor() {
        let mut query = Query::open().expect("opens a query");
        let counter = query
            .add(r"\Processor Information(*)\% Processor Time")
            .expect("has processor counters");
        query.collect().expect("samples");
        let mut early = 0;
        query.read(counter, |_, _| early += 1).expect("reads");
        assert_eq!(early, 0);
        thread::sleep(Duration::from_millis(500));
        query.collect().expect("samples");
        let mut names = Vec::new();
        query
            .read(counter, |name, _| names.push(name.to_owned()))
            .expect("reads");
        assert!(names.iter().any(|name| name == "0,0"), "{names:?}");
        assert!(names.iter().any(|name| name == "_Total"), "{names:?}");
    }

    #[test]
    fn an_unknown_counter_is_an_error() {
        let mut query = Query::open().expect("opens a query");
        assert!(query.add(r"\No Such Thing(*)\Value").is_err());
    }

    #[test]
    fn a_counter_of_another_query_is_never_followed_to_its_handle() {
        let mut query = Query::open().expect("opens a query");
        let error = query.read(Counter(0), |_, _| {}).expect_err("has none");
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
