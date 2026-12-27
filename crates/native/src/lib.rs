//! Safe wrappers over the Windows calls that the collectors need.
//!
//! Nothing here decides what a value means: the collectors do. Everything is read-only and works
//! without administrator rights. This is the only crate that may contain unsafe code for
//! measurements. Buffers that Windows returns are taken apart by safe code, whose tests run on
//! every system.

#[cfg(any(windows, test))]
mod layout;

#[cfg(windows)]
mod windows;

#[cfg(windows)]
pub use self::windows::*;
