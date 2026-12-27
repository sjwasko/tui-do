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

/// The narrowest task list worth drawing.
pub const LIST_MIN: u16 = 30;

/// The narrowest the sidebar can be made by hand.
pub const SIDEBAR_MIN: u16 = 16;

/// The narrowest the preview can be made by hand.
pub const PREVIEW_MIN: u16 = 24;

/// How many columns one press of `>` or `<` moves an edge.
pub const RESIZE_STEP: u16 = 5;

/// The edit form's width, and the lines its description gets, until the user resizes it.
const EDIT_WIDTH: u16 = 72;
const EDIT_LINES: u16 = 4;

/// The least of each that resizing leaves.
const EDIT_WIDTH_MIN: u16 = 40;
const EDIT_LINES_MIN: u16 = 2;

/// Everything in the edit form but the description: six one-line fields and the border.
pub const EDIT_CHROME: u16 = 8;

/// The edit form's labels: room for the widest and its colon.
pub const EDIT_GUTTER: u16 = 13;

/// How wide the text is in an edit form this wide: less the border, the labels and a
/// cell for the caret after a full line.
#[must_use]
pub const fn edit_text_width(form: u16) -> u16 {
    form.saturating_sub(2 + EDIT_GUTTER + 1)
}

/// The sizes the user chose, where they chose any. `None` follows the terminal.
///
/// The list has none of its own: it is whatever the other two leave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Widths {
    /// The project tree's.
    pub sidebar: Option<u16>,
    /// The task preview's.
    pub preview: Option<u16>,
    /// The edit form's.
    pub edit_width: Option<u16>,
    /// The lines the edit form gives the description.
    pub edit_lines: Option<u16>,
}

impl Widths {
    /// Read back what [`Display`](std::fmt::Display) wrote. Anything else is no choice.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        let mut widths = value.split(' ').map(|width| width.parse().ok());
        Self {
            sidebar: widths.next().flatten(),
            preview: widths.next().flatten(),
            edit_width: widths.next().flatten(),
            edit_lines: widths.next().flatten(),
        }
    }

    /// The edit form's width on this screen, and the lines its description gets.
    ///
    /// A screen too short for the ordinary form clips it, and the form scrolls.
    #[must_use]
    pub fn edit_size(&self, (width, height): (u16, u16)) -> (u16, u16) {
        let most = height.saturating_sub(EDIT_CHROME).max(EDIT_LINES);
        (
            self.edit_width
                .map_or(EDIT_WIDTH, |chosen| chosen.max(EDIT_WIDTH_MIN))
                .min(width),
            self.edit_lines
                .map_or(EDIT_LINES, |chosen| chosen.max(EDIT_LINES_MIN))
                .min(most),
        )
    }

    /// Make the edit form wider or narrower by `columns`, and taller or shorter by
    /// `lines`. A side that is not moved keeps what it had, chosen or not.
    #[must_use]
    pub fn resize_edit(mut self, screen: (u16, u16), columns: i16, lines: i16) -> Self {
        let (width, height) = self.edit_size(screen);
        let (widest, tallest) = Self {
            edit_width: Some(u16::MAX),
            edit_lines: Some(u16::MAX),
            ..self
        }
        .edit_size(screen);
        let moved = |now: u16, by: i16, least: u16, most: u16| {
            now.saturating_add_signed(by).max(least.min(now)).min(most)
        };
        if columns != 0 {
            self.edit_width = Some(moved(width, columns, EDIT_WIDTH_MIN, widest));
        }
        if lines != 0 {
            self.edit_lines = Some(moved(height, lines, EDIT_LINES_MIN, tallest));
        }
        self
    }
}

impl std::fmt::Display for Widths {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = |width: Option<u16>| width.map_or_else(|| "-".to_string(), |w| w.to_string());
        write!(
            f,
            "{} {} {} {}",
            text(self.sidebar),
            text(self.preview),
            text(self.edit_width),
            text(self.edit_lines)
        )
    }
}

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
///
/// Whether a pane shows is decided at its ordinary width, so a chosen one can never hide
/// it: a choice too wide for this terminal is squeezed, and comes back when there is room.
#[must_use]
pub fn frames(width: u16, height: u16, sidebar: bool, preview: bool, widths: Widths) -> Frames {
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

    let sidebar = sidebar && width.saturating_sub(sidebar_width(width)) >= LIST_MIN;
    let taken = if sidebar { sidebar_width(width) } else { 0 };
    let preview = preview && width.saturating_sub(taken + preview_width(width)) >= LIST_MIN;

    let left = if sidebar {
        let beside = LIST_MIN + if preview { PREVIEW_MIN } else { 0 };
        let wanted = widths.sidebar.unwrap_or_else(|| sidebar_width(width));
        wanted.clamp(SIDEBAR_MIN, width - beside)
    } else {
        0
    };
    let right = if preview {
        let wanted = widths.preview.unwrap_or_else(|| preview_width(width));
        wanted.clamp(PREVIEW_MIN, width - left - LIST_MIN)
    } else {
        0
    };
    let column = |x, width| Rect::new(x, body_top, width, body_height);

    Frames {
        header,
        sidebar: sidebar.then(|| column(0, left)),
        list: column(left, width - left - right),
        preview: preview.then(|| column(width - right, right)),
        status,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_panes_tile_the_body_without_overlapping() {
        let frames = frames(160, 50, true, true, Widths::default());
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
        let frames = frames(45, 20, true, true, Widths::default());
        assert!(frames.sidebar.is_none());
        assert!(frames.preview.is_none());
        assert_eq!(frames.list.width, 45);
    }

    #[test]
    fn the_preview_yields_before_the_sidebar_does() {
        let frames = frames(75, 30, true, true, Widths::default());
        assert!(frames.sidebar.is_some());
        assert!(frames.preview.is_none());
    }

    #[test]
    fn the_rows_are_the_box_less_its_border_and_headings() {
        let wide = frames(120, 40, false, false, Widths::default());
        assert_eq!(wide.list_body().height, 40 - 1 - 1 - 2 - 1);
        assert_eq!(wide.list_text_width(), 120 - 2 - 2);

        // A phone spends no rows on the strip or the headings.
        let phone = frames(45, 20, false, false, Widths::default());
        assert!(phone.compact());
        assert_eq!(phone.list_heading().height, 0);
        assert_eq!(phone.list_body().height, 20 - 1 - 2);
    }

    #[test]
    fn no_size_is_too_small_to_lay_out() {
        for width in 0..12 {
            for height in 0..12 {
                let frames = frames(width, height, true, true, Widths::default());
                assert!(frames.list_body().bottom() <= height.max(1) + 1);
                assert!(frames.status.bottom() <= height);
            }
        }
    }

    #[test]
    fn a_chosen_width_never_hides_a_pane_or_crushes_the_list() {
        for width in 0..400 {
            let plain = frames(width, 30, true, true, Widths::default());
            for chosen in [0, 1, 40, 192, u16::MAX] {
                let widths = Widths {
                    sidebar: Some(chosen),
                    preview: Some(chosen),
                    ..Widths::default()
                };
                let sized = frames(width, 30, true, true, widths);
                assert_eq!(sized.sidebar.is_some(), plain.sidebar.is_some());
                assert_eq!(sized.preview.is_some(), plain.preview.is_some());
                let side = sized.sidebar.map_or(0, |pane| pane.width);
                let right = sized.preview.map_or(0, |pane| pane.width);
                assert_eq!(side + sized.list.width + right, width);
                if sized.sidebar.is_some() {
                    assert!(side >= SIDEBAR_MIN && sized.list.width >= LIST_MIN);
                }
                if sized.preview.is_some() {
                    assert!(right >= PREVIEW_MIN && sized.list.width >= LIST_MIN);
                }
            }
        }
    }

    #[test]
    fn chosen_widths_read_back_as_written() {
        for (sidebar, preview) in [(None, None), (Some(20), None), (None, Some(192))] {
            let widths = Widths {
                sidebar,
                preview,
                edit_width: preview,
                edit_lines: sidebar,
            };
            assert_eq!(Widths::parse(&widths.to_string()), widths);
        }
        // Written before the edit form had a size.
        let old = Widths::parse("- 192");
        assert_eq!((old.preview, old.edit_width), (Some(192), None));
        for junk in ["", "wide", "-5 x", "99999999 -"] {
            assert_eq!(Widths::parse(junk), Widths::default(), "{junk:?}");
        }
    }
}
