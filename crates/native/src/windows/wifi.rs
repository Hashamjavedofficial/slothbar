//! Wi-Fi signal and name, and whether a connection is metered.
//!
//! Since Windows 11 24H2 some Wi-Fi calls ask the user for location access. The ones here do not,
//! according to
//! <https://learn.microsoft.com/windows/win32/nativewifi/wi-fi-access-location-changes>.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::io;
use std::mem;
use std::ptr;
use std::sync::OnceLock;

use windows::Networking::Connectivity::{
    ConnectionProfile, NetworkConnectivityLevel, NetworkCostType, NetworkInformation,
};
use windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE};
use windows::Win32::NetworkManagement::WiFi::wlan_intf_opcode_rssi;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{GUID, PCSTR, s, w};

use super::error;

/// The first client version that has the calls used here.
const CLIENT_VERSION: u32 = 2;

type Open = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
type Close = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type Query = unsafe extern "system" fn(
    HANDLE,
    *const GUID,
    i32,
    *const c_void,
    *mut u32,
    *mut *mut c_void,
    *mut i32,
) -> u32;
type Free = unsafe extern "system" fn(*const c_void);

/// The Wi-Fi library. Windows Server lacks it by default, so a normal import would keep the whole
/// program from starting there.
#[derive(Clone, Copy)]
struct Library {
    open: Open,
    close: Close,
    query: Query,
    free: Free,
}

fn library() -> io::Result<Library> {
    static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();
    LIBRARY
        .get_or_init(load)
        .ok_or_else(|| io::ErrorKind::Unsupported.into())
}

fn load() -> Option<Library> {
    // SAFETY: the name is a constant, and the search is limited to the system folder.
    let module =
        unsafe { LoadLibraryExW(w!("wlanapi.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }.ok()?;
    // SAFETY: the module stays loaded for the life of the process.
    let find = |name: PCSTR| unsafe { GetProcAddress(module, name) };
    // SAFETY: each type is the documented signature of the function with that name.
    unsafe {
        Some(Library {
            open: mem::transmute::<unsafe extern "system" fn() -> isize, Open>(find(s!(
                "WlanOpenHandle"
            ))?),
            close: mem::transmute::<unsafe extern "system" fn() -> isize, Close>(find(s!(
                "WlanCloseHandle"
            ))?),
            query: mem::transmute::<unsafe extern "system" fn() -> isize, Query>(find(s!(
                "WlanQueryInterface"
            ))?),
            free: mem::transmute::<unsafe extern "system" fn() -> isize, Free>(find(s!(
                "WlanFreeMemory"
            ))?),
        })
    }
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS.0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code.cast_signed()))
    }
}

/// The signal of a connected Wi-Fi adapter in dBm, usually from -100 to -30.
///
/// # Errors
///
/// Returns an error if the adapter is not connected or Windows has no Wi-Fi support.
pub fn signal_dbm(adapter: &[u8; 16]) -> io::Result<i32> {
    let library = library()?;
    let adapter = guid(adapter);
    let mut session = HANDLE::default();
    let mut version = 0;
    // SAFETY: both results point to live variables.
    check(unsafe { (library.open)(CLIENT_VERSION, ptr::null(), &mut version, &mut session) })?;
    let mut size = 0;
    let mut data = ptr::null_mut();
    // SAFETY: the session is open, and every pointer is valid or documented as optional.
    let code = unsafe {
        (library.query)(
            session,
            &adapter,
            wlan_intf_opcode_rssi.0,
            ptr::null(),
            &mut size,
            &mut data,
            ptr::null_mut(),
        )
    };
    let mut level = Err(io::ErrorKind::InvalidData.into());
    if code == ERROR_SUCCESS.0 && !data.is_null() {
        if size as usize >= size_of::<i32>() {
            // SAFETY: Windows returned at least four bytes. The value is documented as a LONG.
            level = Ok(unsafe { data.cast::<i32>().read_unaligned() });
        }
        // SAFETY: Windows allocated the block, and nothing uses it any more.
        unsafe { (library.free)(data) };
    }
    // SAFETY: the session is open and not used afterwards.
    let _ = unsafe { (library.close)(session, ptr::null()) };
    check(code)?;
    level
}

/// The name of the Wi-Fi network that an adapter is connected to. This is personal data.
///
/// # Errors
///
/// Returns an error if Windows refuses the name.
pub fn connected_name(adapter: &[u8; 16]) -> io::Result<Option<String>> {
    let adapter = guid(adapter);
    let is_connected = |profile: &ConnectionProfile| -> windows::core::Result<bool> {
        Ok(profile.IsWlanConnectionProfile()?
            && profile.GetNetworkConnectivityLevel()? != NetworkConnectivityLevel::None
            && profile.NetworkAdapter()?.NetworkAdapterId()? == adapter)
    };
    for profile in NetworkInformation::GetConnectionProfiles().map_err(error)? {
        // Windows also lists remembered networks, some of which have no adapter.
        if is_connected(&profile).unwrap_or(false) {
            let name = profile
                .WlanConnectionProfileDetails()
                .and_then(|details| details.GetConnectedSsid())
                .map_err(error)?
                .to_string_lossy();
            return Ok(Some(name).filter(|name| !name.is_empty()));
        }
    }
    Ok(None)
}

/// Whether the user or the provider marked the internet connection as paid by volume. `None`
/// without a connection or if Windows does not know.
///
/// # Errors
///
/// Returns an error if Windows cannot be asked.
pub fn metered() -> io::Result<Option<bool>> {
    // Without a connection this is an error with a success code.
    let Ok(profile) = NetworkInformation::GetInternetConnectionProfile() else {
        return Ok(None);
    };
    let cost = profile
        .GetConnectionCost()
        .and_then(|cost| cost.NetworkCostType())
        .map_err(error)?;
    Ok(match cost {
        NetworkCostType::Unrestricted => Some(false),
        NetworkCostType::Fixed | NetworkCostType::Variable => Some(true),
        _ => None,
    })
}

/// Reads the byte order that Windows uses in memory.
fn guid(bytes: &[u8; 16]) -> GUID {
    let [a, b, c, d, e, f, g, h, rest @ ..] = *bytes;
    GUID {
        data1: u32::from_le_bytes([a, b, c, d]),
        data2: u16::from_le_bytes([e, f]),
        data3: u16::from_le_bytes([g, h]),
        data4: rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_keep_their_order() {
        let expected = GUID::from_u128(0x0102_0304_0506_0708_090a_0b0c_0d0e_0f10);
        let bytes = [4, 3, 2, 1, 6, 5, 8, 7, 9, 10, 11, 12, 13, 14, 15, 16];
        assert_eq!(guid(&bytes), expected);
    }

    #[test]
    fn an_unknown_adapter_has_neither_signal_nor_name() {
        assert!(signal_dbm(&[1; 16]).is_err());
        assert!(!matches!(connected_name(&[1; 16]), Ok(Some(_))));
    }

    #[test]
    fn asking_about_the_cost_does_not_fail_the_program() {
        let _ = metered();
    }
}
