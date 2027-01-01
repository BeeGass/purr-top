//! A small, read-only view shared by the desktop window and the independent widget.
//! Job specifications, logs and raw connection errors stay in their original process.
mod summary;
pub use summary::{Card, Job, Summary};

#[cfg(all(target_os = "linux", feature = "desktop"))]
mod linux;
#[cfg(all(target_os = "linux", feature = "desktop"))]
pub use linux::listen;

use crate::{client::Mode, monitor::Feed, templates::Settings};
use serde::Serialize;

/// One redacted JSON frame for a desktop bar.
#[derive(Serialize)]
pub struct Frame {
    /// Backend display label, including a mock or read-only indication.
    pub backend: &'static str,
    /// Palette preference. None follows the system theme.
    pub light: Option<bool>,
    /// Graphite and Paper accent colors, in that order.
    pub accent: [String; 2],
    /// Whether the latest queue read failed.
    pub offline: bool,
    /// Current or last-known queue, absent until the first success.
    pub summary: Option<Summary>,
}

/// Project a feed into the limited fields exposed to a bar.
#[must_use]
pub fn frame(mode: Mode, settings: &Settings, feed: &Feed) -> Frame {
    let [_, _, dark, light] = settings.accent.colors();
    Frame {
        backend: match mode {
            Mode::Cli => "CLI",
            Mode::Mock => "Mock cluster",
            Mode::Http => "HTTP · Read only",
        },
        light: (!settings.follow_system).then_some(settings.light),
        accent: [dark, light].map(|ink| format!("#{ink:06x}")),
        offline: feed.offline.is_some(),
        summary: feed
            .snapshot
            .synced
            .map(|_| summary::summarize(&feed.snapshot)),
    }
}
