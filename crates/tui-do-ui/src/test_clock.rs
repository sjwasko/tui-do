//! The fixed clock the unit tests in this crate share.
//!
//! Pinned to an instant and to UTC, so no test depends on today's date or on
//! the zone of the machine it runs on.
#![allow(clippy::unwrap_used)]

use tui_do_core::ZonedTime;

/// Monday 2026-08-24, 12:00 UTC.
pub(crate) fn now() -> jiff::Timestamp {
    "2026-08-24T12:00:00Z".parse::<jiff::Timestamp>().unwrap()
}

/// The same instant as the reader's clock shows it, at a zero offset. A test that needs a
/// real offset parses its own.
pub(crate) fn here() -> ZonedTime {
    now().to_zoned_datetime(jiff::tz::TimeZone::UTC)
}
