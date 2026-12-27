//! Names, icons and roles of running programs.
#![allow(unsafe_code)]

use std::io;

use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{FILETIME, UNICODE_STRING};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP,
    ReleaseDC,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW,
};
use windows::core::{PCWSTR, PWSTR};

use super::OwnedHandle;
use crate::layout::unix_seconds;

/// A running process, opened with the least access that answers questions about it.
pub struct Process(OwnedHandle);

/// The executable file of a process. The path stays private to this module because it can contain
/// the user's name.
#[derive(PartialEq, Eq, Hash)]
pub struct Executable(Vec<u16>);

/// Pixels of an icon: rows from top to bottom, with red, green, blue and alpha.
pub struct Icon {
    /// Width and height.
    pub size: u32,
    /// Four bytes per pixel, not multiplied by alpha.
    pub rgba: Vec<u8>,
}

impl Process {
    /// Opens the process with this id, if it is still the one that started at `started_at`
    /// (seconds since the Unix epoch).
    ///
    /// # Errors
    ///
    /// Returns an error if the process is gone or belongs to another user.
    pub fn open(pid: u32, started_at: u64) -> io::Result<Self> {
        // SAFETY: has no preconditions, and the new handle has one owner.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) };
        let process = Self(OwnedHandle(handle.map_err(super::error)?));
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: the handle is open and the pointers are writable.
        unsafe { GetProcessTimes(process.0.0, created, exited, kernel, user) }
            .map_err(super::error)?;
        let created = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        if unix_seconds(created) == started_at {
            Ok(process)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    /// The file the process runs.
    ///
    /// # Errors
    ///
    /// Returns the system's error.
    pub fn executable(&self) -> io::Result<Executable> {
        let mut path = vec![0; 32 * 1024];
        let mut length = path.len() as u32;
        // SAFETY: the handle is open and the buffer holds `length` units.
        unsafe {
            QueryFullProcessImageNameW(
                self.0.0,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            )
        }
        .map_err(super::error)?;
        path.truncate(length as usize);
        path.push(0);
        Ok(Executable(path))
    }

    /// Passes the command line to `inspect` and returns only its answer. Command lines can contain
    /// private text, so keep nothing of it.
    ///
    /// # Errors
    ///
    /// Returns an error if Windows does not give the command line.
    pub fn with_command_line<R>(&self, inspect: impl FnOnce(&str) -> R) -> io::Result<R> {
        let mut buffer = vec![0_u64; 512];
        for _ in 0..2 {
            let size = size_of_val(&*buffer) as u32;
            let mut needed = 0;
            // SAFETY: the handle is open, and the buffer is writable, aligned to 8 bytes and
            // `size` bytes long.
            let status = unsafe {
                NtQueryInformationProcess(
                    self.0.0,
                    ProcessCommandLineInformation,
                    buffer.as_mut_ptr().cast(),
                    size,
                    &mut needed,
                )
            };
            if status.is_ok() {
                // SAFETY: on success the buffer starts with this structure, whose text follows in
                // the same buffer.
                let text = unsafe {
                    let text = &*buffer.as_ptr().cast::<UNICODE_STRING>();
                    if text.Buffer.is_null() {
                        &[][..]
                    } else {
                        std::slice::from_raw_parts(text.Buffer.0, usize::from(text.Length) / 2)
                    }
                };
                return Ok(inspect(&String::from_utf16_lossy(text)));
            }
            if needed <= size {
                return Err(super::status_error(status));
            }
            buffer.resize((needed as usize).div_ceil(8), 0);
        }
        Err(io::Error::other("the command line keeps growing"))
    }
}

impl Executable {
    /// The description that the publisher put in the file, such as "Google Chrome".
    #[must_use]
    pub fn description(&self) -> Option<String> {
        let path = PCWSTR(self.0.as_ptr());
        // SAFETY: the path ends with a zero.
        let size = unsafe { GetFileVersionInfoSizeW(path, None) };
        if size == 0 {
            return None;
        }
        let mut block = vec![0_u64; (size as usize).div_ceil(8)];
        // SAFETY: the path ends with a zero and the buffer is writable and `size` bytes long.
        unsafe { GetFileVersionInfoW(path, None, size, block.as_mut_ptr().cast()) }.ok()?;

        // The first language in the file, then US English, which some files use without listing.
        let mut tables = vec![0x0409_04b0, 0x0409_04e4];
        if let Some(translation) = version_value(&block, r"\VarFileInfo\Translation")
            && let [language_low, language_high, page_low, page_high, ..] = translation
        {
            let language = u16::from_le_bytes([*language_low, *language_high]);
            let page = u16::from_le_bytes([*page_low, *page_high]);
            tables.insert(0, u32::from(language) << 16 | u32::from(page));
        }
        tables.into_iter().find_map(|table| {
            let value = version_value(
                &block,
                &format!(r"\StringFileInfo\{table:08x}\FileDescription"),
            )?;
            let units: Vec<u16> = value
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            let text = super::text(&units).trim().to_owned();
            (!text.is_empty()).then_some(text)
        })
    }

    /// The main icon, scaled to `size` pixels.
    #[must_use]
    pub fn icon(&self, size: u32) -> Option<Icon> {
        // This call accepts no longer path.
        let mut path = [0; 260];
        path.get_mut(..self.0.len())?.copy_from_slice(&self.0);
        let mut icons = [HICON::default()];
        let side = i32::try_from(size).ok()?;
        // SAFETY: the path ends with a zero, and `icons` has room for the one icon requested.
        let count =
            unsafe { PrivateExtractIconsW(&path, 0, side, side, Some(&mut icons), None, 0) };
        if count != 1 || icons[0].is_invalid() {
            return None;
        }
        let rgba = pixels(icons[0], size);
        // SAFETY: the icon is ours and not used afterwards.
        let _ = unsafe { DestroyIcon(icons[0]) };
        rgba.map(|rgba| Icon { size, rgba })
    }
}

/// The value at `path` in a version resource. For text, the length Windows returns is in units, so
/// this returns bytes up to the end of the block and the caller stops at the zero.
fn version_value<'a>(block: &'a [u64], path: &str) -> Option<&'a [u8]> {
    let path = super::wide(path);
    let mut value = std::ptr::null_mut();
    let mut length = 0;
    // SAFETY: the block came from GetFileVersionInfoW, the path ends with a zero, and the pointers
    // are writable.
    let found = unsafe {
        VerQueryValueW(
            block.as_ptr().cast(),
            PCWSTR(path.as_ptr()),
            &mut value,
            &mut length,
        )
    };
    if !found.as_bool() || value.is_null() || length == 0 {
        return None;
    }
    let bytes = super::as_bytes(block, usize::MAX);
    let offset = value.addr().checked_sub(bytes.as_ptr().addr())?;
    bytes.get(offset..)
}

fn pixels(icon: HICON, size: u32) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    // SAFETY: the icon is valid and the pointer is writable.
    unsafe { GetIconInfo(icon, &mut info) }.ok()?;
    let color = bitmap(info.hbmColor, size);
    let mask = bitmap(info.hbmMask, size);
    for handle in [info.hbmColor, info.hbmMask] {
        if !handle.is_invalid() {
            // SAFETY: GetIconInfo gave us these copies, and they are not used afterwards.
            let _ = unsafe { DeleteObject(handle.into()) };
        }
    }
    let mut pixels = color?;
    // Old icons have no alpha. Their mask is white where the icon is transparent.
    let has_alpha = pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0);
    for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel.swap(0, 2);
        if !has_alpha {
            let masked = mask
                .as_ref()
                .and_then(|mask| mask.get(index * 4))
                .is_some_and(|value| *value != 0);
            pixel[3] = if masked { 0 } else { 255 };
        }
    }
    Some(pixels)
}

/// Blue, green, red and alpha of a square bitmap, from the top row down.
fn bitmap(handle: HBITMAP, size: u32) -> Option<Vec<u8>> {
    if handle.is_invalid() {
        return None;
    }
    let side = i32::try_from(size).ok()?;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            // Negative means from the top down.
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut pixels = vec![0; size as usize * size as usize * 4];
    // SAFETY: the bitmap is valid, and the buffer holds `size` rows of `size` 32-bit pixels, as
    // the header says. The screen's device context is released again.
    let rows = unsafe {
        let screen = GetDC(None);
        let rows = GetDIBits(
            screen,
            handle,
            0,
            size,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, screen);
        rows
    };
    (rows == side).then_some(pixels)
}

#[cfg(test)]
mod tests {
    use super::super::processes::ProcessList;
    use super::*;

    fn own_start() -> u64 {
        let mut list = ProcessList::default();
        list.refresh().expect("reads the process list");
        let mut started_at = 0;
        list.for_each(|entry, _| {
            if entry.pid == std::process::id() {
                started_at = entry.started_at();
            }
        });
        started_at
    }

    #[test]
    fn answers_only_for_the_right_start_time() {
        let started_at = own_start();
        let process = Process::open(std::process::id(), started_at).expect("opens this process");
        assert!(Process::open(std::process::id(), started_at + 100).is_err());
        let executable = process.executable().expect("knows its file");
        // A test program has no version resource and no icon. That must not be an error.
        assert_eq!(executable.description(), None);
        assert!(executable.icon(32).is_none());
    }

    #[test]
    fn describes_a_system_program() {
        let path = Executable(super::super::wide(r"C:\Windows\regedit.exe"));
        assert!(path.description().is_some());
        let icon = path.icon(32).expect("has an icon");
        assert_eq!(icon.rgba.len(), 32 * 32 * 4);
        let opaque = icon
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| pixel[3] > 0);
        assert!(opaque.count() > 32, "the icon is empty");
    }

    // Wine 9 does not implement this call, so the test needs real Windows.
    #[test]
    fn reads_a_command_line() {
        let process = Process::open(std::process::id(), own_start()).expect("opens this process");
        let first = std::env::args().next().expect("has a name");
        let found = process.with_command_line(|line| line.contains(&first));
        assert!(found.expect("reads the command line"));
    }
}
