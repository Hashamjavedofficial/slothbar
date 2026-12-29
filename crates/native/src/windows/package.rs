//! Whether SlothBar runs from a Windows app package, as the Microsoft Store installs it.

use std::sync::OnceLock;

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Storage::Packaging::Appx::{
    GetCurrentPackageFamilyName, PACKAGE_FAMILY_NAME_MAX_LENGTH,
};
use windows::core::PWSTR;

use super::text;

/// The name of the package family, which stays the same in every version. `None` if SlothBar was
/// installed or unpacked without a package.
#[must_use]
pub fn family_name() -> Option<&'static str> {
    static NAME: OnceLock<Option<String>> = OnceLock::new();
    NAME.get_or_init(read).as_deref()
}

#[allow(unsafe_code)]
fn read() -> Option<String> {
    let mut buffer = [0_u16; PACKAGE_FAMILY_NAME_MAX_LENGTH as usize + 1];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer has the length that is passed.
    let result =
        unsafe { GetCurrentPackageFamilyName(&mut length, Some(PWSTR(buffer.as_mut_ptr()))) };
    (result == ERROR_SUCCESS).then(|| text(&buffer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_has_no_package() {
        assert_eq!(family_name(), None);
    }
}
