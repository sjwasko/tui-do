//! The due-date headings the list is divided under: Overdue, Today, This week and so on.
//!
//! Asked by the renderer, which draws the headings, and by the scroll maths in `update`,
//! which has to leave room for them.

use tui_do_core::store::due_soon_before;
use tui_do_core::ZonedTime;

/// One stretch of due dates. In the order a list sorted by due date meets them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueGroup {
    /// The due date has passed.
    Overdue,
    /// Due before midnight.
    Today,
    /// Due within the days the Due soon list covers.
    Week,
    /// Due after that.
    Later,
    /// No due date.
    None,
}

impl DueGroup {
    /// The group one date falls in.
    #[must_use]
    pub fn of(due: Option<jiff::Timestamp>, now: &ZonedTime) -> Self {
        DueGroups::new(now).of(due)
    }
}

/// Where the groups divide, worked out once for a whole list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DueGroups {
    now: jiff::Timestamp,
    midnight: jiff::Timestamp,
    week: jiff::Timestamp,
}

impl DueGroups {
    /// The divisions as of `now`, by the user's calendar.
    #[must_use]
    pub fn new(now: &ZonedTime) -> Self {
        Self {
            now: now.timestamp(),
            midnight: tui_do_core::store::midnight_after(now, 0),
            week: due_soon_before(now),
        }
    }

    /// The group one date falls in.
    #[must_use]
    pub fn of(&self, due: Option<jiff::Timestamp>) -> DueGroup {
        match due {
            None => DueGroup::None,
            Some(due) if due < self.now => DueGroup::Overdue,
            Some(due) if due < self.midnight => DueGroup::Today,
            Some(due) if due < self.week => DueGroup::Week,
            Some(_) => DueGroup::Later,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_groups_divide_at_now_and_at_the_users_midnights() {
        let now: ZonedTime = "2027-03-12T15:00:00-05:00[-05:00]".parse().unwrap();
        let groups = DueGroups::new(&now);
        let of = |at: &str| groups.of(Some(at.parse().unwrap()));
        assert_eq!(of("2027-03-12T14:59:59-05:00"), DueGroup::Overdue);
        assert_eq!(of("2027-03-12T23:59:59-05:00"), DueGroup::Today);
        assert_eq!(of("2027-03-13T00:00:00-05:00"), DueGroup::Week);
        assert_eq!(of("2027-03-19T23:59:59-05:00"), DueGroup::Week);
        assert_eq!(of("2027-03-20T00:00:00-05:00"), DueGroup::Later);
        assert_eq!(groups.of(None), DueGroup::None);
    }
}
