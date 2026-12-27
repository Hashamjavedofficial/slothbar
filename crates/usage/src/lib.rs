//! Usage totals, data plans, alerts and reports over recorded history.
//!
//! This crate connects storage, analytics and notifications. [`UsageQueries`] answers questions
//! about a history database, and the command line tool uses it directly. [`UsageService`] runs it
//! on a background thread for the desktop application, so that no view ever waits for the disk.

mod alerts;
mod queries;
mod service;
#[cfg(test)]
mod tests;

pub use alerts::plan_alerts;
pub use queries::UsageQueries;
pub use service::{Answer, ServiceConfig, UsageService};
