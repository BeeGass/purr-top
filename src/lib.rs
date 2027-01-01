//! Scheduler adapters, queue data and local preferences for purr-top.

#![deny(missing_docs)]

/// CLI, HTTPS and simulated scheduler clients.
pub mod client;
/// Shared scheduler records, submission validation and table ordering.
pub mod model;
/// Read-only scheduler snapshots and retained last-known data.
pub mod monitor;
/// The summary protocol used by the desktop bar widget.
pub mod panel;
/// Local preferences and job template storage.
pub mod templates;
