//! Where the panes go.
//!
//! One function computes every rectangle from the terminal size and which optional panes
//! are showing. `update` uses it to know how many rows a page is; `view` uses it to draw.
//! Two answers to that question would drift apart the first time a border moved.

use ratatui::layout::Rect;

/// Below this width the sidebar hides itself when it is on `Auto`.
pub const SIDEBAR_AUTO_MIN: u16 = 100;

/// Below this width the preview hides itself when it is on `Auto`.
pub const PREVIEW_AUTO_MIN: u16 = 120;

/// Below this width or height the screen is one box: no strip above it, and no column
/// headings in it. The box's own border says which list it is and what sync is doing.
pub const COMPACT_WIDTH: u16 = 60;
/// See [`COMPACT_WIDTH`].
pub const COMPACT_HEIGHT: u16 = 8;

/// The status line.
pub const STATUS_HEIGHT: u16 = 1;

/// Where everything is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frames {
    /// The strip naming the build, what is due and what sync is doing. No height at all on
    /// a compact screen.
    pub header: Rect,
    /// The project tree, when showing.
    pub sidebar: Option<Rect>,
    /// The task list, which is always present.
    pub list: Rect,
    /// The task preview, when showing.
    pub preview: Option<Rect>,
    /// Counts, queued changes and the key hints.
    pub status: Rect,
}

impl Frames {
    /// Whether this screen is too small for the header strip and the column headings.
    #[must_use]
    pub const fn compact(&self) -> bool {
        self.header.height == 0
    }

    /// The column headings, inside the list's box.
    #[must_use]
    pub const fn list_heading(&self) -> Rect {
        let inside = inside(self.list);
        let height = if self.compact() || inside.height == 0 {
            0
        } else {
            1
        };
        Rect { height, ..inside }
    }

    /// Where the task rows go, inside the list's box and under its headings.
    ///
    /// The scroll maths and the renderer both ask here. They have disagreed twice, and each
    /// time the selection walked off the bottom of the screen.
    #[must_use]
    pub const fn list_body(&self) -> Rect {
        let inside = inside(self.list);
        let heading = self.list_heading().height;
        Rect {
            y: inside.y + heading,
            height: inside.height - heading,
            ..inside
        }
    }

    /// The width rows are drawn and measured at: the body less a column either side.
    #[must_use]
    pub const fn list_text_width(&self) -> u16 {
        inside(self.list).width.saturating_sub(2)
    }
}

/// What is left of a box once its border is drawn.
#[must_use]
pub const fn inside(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

/// The width the sidebar takes at this terminal width.
#[must_use]
pub fn sidebar_width(total: u16) -> u16 {
    (total / 5).clamp(20, 32)
}

/// The width the preview takes at this terminal width.
#[must_use]
pub fn preview_width(total: u16) -> u16 {
    (total / 3).clamp(32, 60)
}

/// Lay out a terminal of `width` by `height`.
///
/// The optional panes are dropped in order — preview first, then sidebar — if the
/// remaining width would leave the list unusable, so a very narrow terminal degrades to
/// the list rather than to three unreadable columns.
#[must_use]
pub fn frames(width: u16, height: u16, sidebar: bool, preview: bool) -> Frames {
    /// The narrowest task list worth drawing.
    const LIST_MIN: u16 = 30;

    // The status row is claimed first and always sits on the frame's last row. It holds
    // every prompt and the caret that goes with it; at heights 1-2 it was placed below a
    // full header, which is below the frame, so a prompt drew nowhere and the caret went
    // outside the buffer. The header gives up its row instead.
    let status_height = STATUS_HEIGHT.min(height);
    let compact = width < COMPACT_WIDTH || height < COMPACT_HEIGHT;
    let header = Rect::new(0, 0, width, u16::from(!compact));
    let body_top = header.height;
    let body_height = height.saturating_sub(body_top + status_height);
    let status = Rect::new(0, body_top + body_height, width, status_height);

    let mut left = 0;
    let mut remaining = width;

    let sidebar_rect = if sidebar && remaining.saturating_sub(sidebar_width(width)) >= LIST_MIN {
        let w = sidebar_width(width);
        let rect = Rect::new(left, body_top, w, body_height);
        left += w;
        remaining -= w;
        Some(rect)
    } else {
        None
    };

    let preview_rect = if preview && remaining.saturating_sub(preview_width(width)) >= LIST_MIN {
        let w = preview_width(width);
        remaining -= w;
        Some(Rect::new(left + remaining, body_top, w, body_height))
    } else {
        None
    };

    Frames {
        header,
        sidebar: sidebar_rect,
        list: Rect::new(left, body_top, remaining, body_height),
        preview: preview_rect,
        status,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_tile_the_body_without_overlapping() {
        let frames = frames(160, 50, true, true);
        let sidebar = frames.sidebar.unwrap();
        let preview = frames.preview.unwrap();
        assert_eq!(sidebar.x, 0);
        assert_eq!(sidebar.right(), frames.list.x);
        assert_eq!(frames.list.right(), preview.x);
        assert_eq!(preview.right(), 160);
        assert_eq!(
            frames.header.height + frames.list.height + frames.status.height,
            50
        );
    }

    #[test]
    fn a_narrow_terminal_keeps_the_list_and_drops_the_rest() {
        // Asked for both panes, but a sidebar here would leave the list unreadable. This
        // is the floor under `PaneState`'s own hard minimum, not a duplicate of it: this
        // one holds however the booleans were arrived at.
        let frames = frames(45, 20, true, true);
        assert!(frames.sidebar.is_none());
        assert!(frames.preview.is_none());
        assert_eq!(frames.list.width, 45);
    }

    #[test]
    fn the_preview_yields_before_the_sidebar_does() {
        let frames = frames(75, 30, true, true);
        assert!(frames.sidebar.is_some());
        assert!(frames.preview.is_none());
    }

    #[test]
    fn the_rows_are_the_box_less_its_border_and_headings() {
        let wide = frames(120, 40, false, false);
        assert_eq!(wide.list_body().height, 40 - 1 - 1 - 2 - 1);
        assert_eq!(wide.list_text_width(), 120 - 2 - 2);

        // A phone spends no rows on the strip or the headings.
        let phone = frames(45, 20, false, false);
        assert!(phone.compact());
        assert_eq!(phone.list_heading().height, 0);
        assert_eq!(phone.list_body().height, 20 - 1 - 2);
    }

    #[test]
    fn no_size_is_too_small_to_lay_out() {
        for width in 0..12 {
            for height in 0..12 {
                let frames = frames(width, height, true, true);
                assert!(frames.list_body().bottom() <= height.max(1) + 1);
                assert!(frames.status.bottom() <= height);
            }
        }
    }
}
