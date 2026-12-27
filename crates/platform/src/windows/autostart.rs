//! Starting at sign-in, through the current user's `Run` key.

use std::path::Path;

use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::core::{PCWSTR, w};

use super::util::{from_wide, system, wide};
use crate::ShellError;
use crate::autostart::{Autostart, AutostartState, BACKGROUND_ARGUMENT};

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
/// Where Task Manager and Settings record that the user turned an entry off.
const APPROVED: PCWSTR =
    w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const NAME: PCWSTR = w!("SlothBar");

pub(super) struct RunKey {
    command: String,
}

impl RunKey {
    pub(super) fn new(executable: &Path) -> Self {
        Self {
            command: format!("\"{}\" {BACKGROUND_ARGUMENT}", executable.display()),
        }
    }
}

impl Autostart for RunKey {
    fn state(&self) -> Result<AutostartState, ShellError> {
        let Some(command) = entry()? else {
            return Ok(AutostartState::Disabled);
        };
        Ok(if turned_off() {
            AutostartState::Disabled
        } else if command.eq_ignore_ascii_case(&self.command) {
            AutostartState::Enabled
        } else {
            AutostartState::EnabledElsewhere
        })
    }

    fn set(&self, enabled: bool) -> Result<(), ShellError> {
        if enabled {
            let command = wide(&self.command);
            // SAFETY: the data is a terminated string, and its size is given in bytes.
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    RUN,
                    NAME,
                    REG_SZ.0,
                    Some(command.as_ptr().cast()),
                    (command.len() * 2) as u32,
                )
            }
            .ok()
            .map_err(system)?;
            // The user asks for it here, so an earlier "off" in Task Manager no longer applies.
            delete(APPROVED)
        } else {
            delete(RUN)?;
            delete(APPROVED)
        }
    }
}

fn delete(key: PCWSTR) -> Result<(), ShellError> {
    // SAFETY: both names are terminated strings.
    let result = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, NAME) };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    result.ok().map_err(system)
}

fn entry() -> Result<Option<String>, ShellError> {
    let mut size = 0;
    // SAFETY: without a buffer the call only reports the size.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&raw mut size),
        )
    };
    if result == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    result.ok().map_err(system)?;
    let mut text = vec![0_u16; (size as usize).div_ceil(2) + 1];
    size = (text.len() * 2) as u32;
    // SAFETY: the buffer has the size that is passed.
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(text.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    }
    .ok()
    .map_err(system)?;
    Ok(Some(from_wide(&text)))
}

/// Whether the user turned the entry off in Task Manager. The first byte is odd when it is off.
fn turned_off() -> bool {
    let mut data = [0_u8; 64];
    let mut size = data.len() as u32;
    // SAFETY: the buffer has the size that is passed.
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            APPROVED,
            NAME,
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&raw mut size),
        )
    };
    result.is_ok() && size > 0 && data[0] & 1 == 1
}
