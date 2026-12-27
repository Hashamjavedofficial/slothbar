//! Names and icons of applications, looked up only for the rows a view shows.
//!
//! [`crate::applications`] decides which processes belong to one application.

use std::sync::Arc;

use crate::reading::Reading;
use crate::sample::ProcessKey;

/// How an application presents itself to people.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppDetails {
    /// The product or file description, such as "Google Chrome" for `chrome.exe`.
    pub display_name: Reading<Arc<str>>,
    /// The application's icon.
    pub icon: Reading<Arc<AppIcon>>,
}

/// A square-pixel icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIcon {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Rows from top to bottom, four bytes per pixel: red, green, blue and alpha. The colors are
    /// not multiplied by alpha.
    pub rgba: Vec<u8>,
}

/// Finds application names and icons without blocking the caller.
pub trait AppCatalog: Send + Sync {
    /// Details of a process, or `None` while they load.
    ///
    /// The first call for a process queues it and returns at once, so it is safe while drawing.
    /// Ask only for visible rows. A process that ends before it was looked up gets details whose
    /// fields are unavailable.
    fn details(&self, process: ProcessKey) -> Option<Arc<AppDetails>>;
}
