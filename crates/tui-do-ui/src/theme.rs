//! Colour, as semantic slots rather than literal values.
//!
//! Nothing outside this module names a colour. A row asks for `theme.overdue()`, not for
//! red, which is what makes a second theme a table of values instead of a search through
//! the renderer.
//!
//! Terminal capability arrives from outside rather than being sniffed here: the runtime
//! knows whether it is talking to a truecolor terminal, and `tui-do-ui` stays a pure
//! function of what it is told.

use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};
use tui_do_core::ZonedTime;

use crate::groups::DueGroup;

/// How much colour the terminal can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorDepth {
    /// `NO_COLOR`, or a terminal that says it cannot.
    None,
    /// The sixteen ANSI colours.
    Ansi16,
    /// The 256-colour cube.
    Ansi256,
    /// 24-bit colour.
    #[default]
    TrueColor,
}

/// One colour, with the fallbacks for terminals that cannot show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Shade {
    rgb: (u8, u8, u8),
    ansi: Color,
}

impl Shade {
    const fn new(rgb: (u8, u8, u8), ansi: Color) -> Self {
        Self { rgb, ansi }
    }

    fn at(self, depth: ColorDepth) -> Color {
        match depth {
            ColorDepth::None => Color::Reset,
            ColorDepth::Ansi16 => self.ansi,
            ColorDepth::Ansi256 => Color::Indexed(index_for(self.rgb)),
            ColorDepth::TrueColor => Color::Rgb(self.rgb.0, self.rgb.1, self.rgb.2),
        }
    }
}

/// The nearest colour in the 256-colour cube.
///
/// The greyscale ramp is checked separately: rounding a near-grey through the 6×6×6 cube
/// lands on a visibly tinted colour, which is exactly where muted text lives.
fn index_for((r, g, b): (u8, u8, u8)) -> u8 {
    /// How far the channels may differ and still read as grey on a terminal.
    const GREY_SPREAD: u32 = 24;

    let spread = u32::from(r.max(g).max(b) - r.min(g).min(b));
    if spread < GREY_SPREAD {
        let level = (u32::from(r) + u32::from(g) + u32::from(b)) / 3;
        if level < 8 {
            return 16;
        }
        if level > 248 {
            return 231;
        }
        return 232 + ((level - 8) * 24 / 240).min(23) as u8;
    }
    let axis = |value: u8| -> u32 { (u32::from(value).saturating_sub(35) + 20) / 40 };
    (16 + 36 * axis(r) + 6 * axis(g) + axis(b)).min(231) as u8
}

/// Whose background the screen is drawn on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The terminal's own, transparency included.
    #[default]
    Terminal,
    /// tui-do's light page.
    Light,
    /// tui-do's dark page.
    Dark,
}

impl Mode {
    /// The mode the next press of the key gives.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Terminal => Self::Light,
            Self::Light => Self::Dark,
            Self::Dark => Self::Terminal,
        }
    }

    /// How the mode is remembered between launches.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    /// Read a remembered mode. Anything unknown is the terminal's own.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::Terminal,
        }
    }
}

/// Which set of colours tui-do draws in. Each has a light and a dark half.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSet {
    /// Vikunja's own blue.
    #[default]
    Blue,
    /// A soft green.
    Green,
    /// A quieter blue on warm greys.
    Calm,
}

impl ColorSet {
    /// The set the next press of the key gives.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Blue => Self::Green,
            Self::Green => Self::Calm,
            Self::Calm => Self::Blue,
        }
    }

    /// How the set is remembered between launches.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Calm => "calm",
        }
    }

    /// Read a remembered set. Anything unknown is Vikunja's blue.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "green" => Self::Green,
            "calm" => Self::Calm,
            _ => Self::Blue,
        }
    }
}

/// One value for every colour tui-do draws in.
struct Palette {
    /// The page and the ordinary text on it.
    page: Shade,
    ink: Shade,
    /// Every other task in the list, fainter than a date heading.
    stripe: Shade,
    /// The strips at the top and bottom, and the date headings in the list.
    surface: Shade,
    /// The column headings, and the selected row of a pane that is not being driven.
    panel: Shade,
    /// The form field being typed into.
    field: Shade,
    accent: Shade,
    muted: Shade,
    border: Shade,
    overdue: Shade,
    soon: Shade,
    ok: Shade,
}

const CALM_LIGHT: Palette = Palette {
    page: Shade::new((251, 248, 243), Color::White),
    ink: Shade::new((43, 45, 74), Color::Black),
    stripe: Shade::new((237, 237, 239), Color::Reset),
    surface: Shade::new((219, 224, 233), Color::Reset),
    panel: Shade::new((194, 205, 225), Color::Gray),
    field: Shade::new((182, 196, 221), Color::Gray),
    accent: Shade::new((47, 95, 179), Color::Blue),
    muted: Shade::new((92, 95, 117), Color::DarkGray),
    border: Shade::new((185, 178, 166), Color::Gray),
    overdue: Shade::new((176, 44, 67), Color::Red),
    soon: Shade::new((133, 84, 0), Color::Magenta),
    ok: Shade::new((42, 106, 73), Color::Green),
};

const CALM_DARK: Palette = Palette {
    page: Shade::new((21, 24, 29), Color::Black),
    ink: Shade::new((218, 214, 204), Color::White),
    stripe: Shade::new((32, 39, 49), Color::Reset),
    surface: Shade::new((42, 52, 66), Color::Reset),
    panel: Shade::new((56, 70, 91), Color::DarkGray),
    field: Shade::new((68, 84, 110), Color::DarkGray),
    accent: Shade::new((134, 169, 226), Color::LightBlue),
    muted: Shade::new((160, 166, 176), Color::Gray),
    border: Shade::new((74, 82, 98), Color::DarkGray),
    overdue: Shade::new((238, 130, 112), Color::Red),
    soon: Shade::new((224, 184, 101), Color::Yellow),
    ok: Shade::new((147, 181, 133), Color::Green),
};

const GREEN_LIGHT: Palette = Palette {
    page: Shade::new((248, 249, 245), Color::White),
    ink: Shade::new((36, 48, 43), Color::Black),
    stripe: Shade::new((233, 239, 234), Color::Reset),
    surface: Shade::new((214, 227, 220), Color::Reset),
    panel: Shade::new((189, 210, 202), Color::Gray),
    field: Shade::new((175, 201, 192), Color::Gray),
    accent: Shade::new((31, 107, 87), Color::Green),
    muted: Shade::new((83, 96, 90), Color::DarkGray),
    border: Shade::new((174, 187, 178), Color::Gray),
    overdue: Shade::new((169, 51, 58), Color::Red),
    soon: Shade::new((127, 83, 0), Color::Magenta),
    ok: Shade::new((44, 107, 52), Color::Green),
};

const GREEN_DARK: Palette = Palette {
    page: Shade::new((19, 25, 23), Color::Black),
    ink: Shade::new((214, 222, 216), Color::White),
    stripe: Shade::new((29, 41, 36), Color::Reset),
    surface: Shade::new((37, 55, 48), Color::Reset),
    panel: Shade::new((49, 74, 64), Color::DarkGray),
    field: Shade::new((58, 89, 77), Color::DarkGray),
    accent: Shade::new((124, 196, 168), Color::LightGreen),
    muted: Shade::new((157, 171, 164), Color::Gray),
    border: Shade::new((70, 86, 80), Color::DarkGray),
    overdue: Shade::new((239, 141, 128), Color::Red),
    soon: Shade::new((227, 188, 108), Color::Yellow),
    ok: Shade::new((156, 197, 138), Color::Green),
};

const BLUE_LIGHT: Palette = Palette {
    page: Shade::new((255, 255, 255), Color::White),
    ink: Shade::new((31, 37, 51), Color::Black),
    stripe: Shade::new((240, 244, 252), Color::Reset),
    surface: Shade::new((220, 230, 248), Color::Reset),
    panel: Shade::new((194, 212, 242), Color::Gray),
    field: Shade::new((181, 202, 239), Color::Gray),
    accent: Shade::new((18, 87, 204), Color::Blue),
    muted: Shade::new((86, 94, 112), Color::DarkGray),
    border: Shade::new((180, 188, 203), Color::Gray),
    overdue: Shade::new((179, 38, 30), Color::Red),
    soon: Shade::new((133, 80, 0), Color::Magenta),
    ok: Shade::new((30, 107, 60), Color::Green),
};

const BLUE_DARK: Palette = Palette {
    page: Shade::new((17, 20, 27), Color::Black),
    ink: Shade::new((225, 229, 238), Color::White),
    stripe: Shade::new((28, 36, 51), Color::Reset),
    surface: Shade::new((37, 49, 70), Color::Reset),
    panel: Shade::new((50, 67, 98), Color::DarkGray),
    field: Shade::new((59, 81, 119), Color::DarkGray),
    accent: Shade::new((122, 171, 255), Color::LightBlue),
    muted: Shade::new((154, 163, 181), Color::Gray),
    border: Shade::new((70, 80, 102), Color::DarkGray),
    overdue: Shade::new((255, 142, 132), Color::Red),
    soon: Shade::new((237, 190, 98), Color::Yellow),
    ok: Shade::new((134, 203, 155), Color::Green),
};

/// A palette, resolved for one terminal.
///
/// By default no background is painted: doing so loses the user's transparency, their
/// colour scheme and their eyes' idea of what a terminal looks like. Light and dark mode
/// paint one because the user asked for it, in [`Theme::paint`] and nowhere else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Theme {
    depth: ColorDepth,
    mode: Mode,
    colors: ColorSet,
}

impl Theme {
    /// The theme for a terminal of this depth, on the terminal's own background.
    #[must_use]
    pub const fn new(depth: ColorDepth) -> Self {
        Self {
            depth,
            mode: Mode::Terminal,
            colors: ColorSet::Blue,
        }
    }

    /// The same theme in another mode.
    #[must_use]
    pub const fn with_mode(self, mode: Mode) -> Self {
        Self { mode, ..self }
    }

    /// The mode in force.
    #[must_use]
    pub const fn mode(self) -> Mode {
        self.mode
    }

    /// The same theme in another set of colours.
    #[must_use]
    pub const fn with_colors(self, colors: ColorSet) -> Self {
        Self { colors, ..self }
    }

    /// The set of colours in force.
    #[must_use]
    pub const fn colors(self) -> ColorSet {
        self.colors
    }

    /// Whether the terminal shows colour at all, without which there are no modes.
    #[must_use]
    pub fn has_colour(self) -> bool {
        self.depth != ColorDepth::None
    }

    const fn palette(self) -> &'static Palette {
        let light = matches!(self.mode, Mode::Light);
        match (self.colors, light) {
            (ColorSet::Blue, true) => &BLUE_LIGHT,
            (ColorSet::Blue, false) => &BLUE_DARK,
            (ColorSet::Green, true) => &GREEN_LIGHT,
            (ColorSet::Green, false) => &GREEN_DARK,
            (ColorSet::Calm, true) => &CALM_LIGHT,
            (ColorSet::Calm, false) => &CALM_DARK,
        }
    }

    /// Whether tui-do draws its own background. Shaded strips only make sense on one: the
    /// terminal's could be any colour.
    fn paints(self) -> bool {
        self.mode != Mode::Terminal && self.has_colour()
    }

    fn shaded(self, shade: Shade) -> Style {
        if self.paints() {
            Style::new().bg(shade.at(self.depth))
        } else {
            Style::new()
        }
    }

    /// Give every cell that was left to the terminal the mode's own colours.
    ///
    /// Run once over the finished frame rather than asked of each widget, so a new pane
    /// or modal cannot forget it.
    pub fn paint(self, buffer: &mut Buffer) {
        if !self.paints() {
            return;
        }
        let page = self.palette().page.at(self.depth);
        let ink = self.palette().ink.at(self.depth);
        for cell in &mut buffer.content {
            if cell.bg == Color::Reset {
                cell.bg = page;
            }
            if cell.fg == Color::Reset {
                cell.fg = ink;
            }
        }
    }

    /// Ordinary text: whatever the terminal's foreground is.
    #[must_use]
    pub const fn text(self) -> Style {
        Style::new()
    }

    /// Secondary text — counts, hints, empty values.
    #[must_use]
    pub fn muted(self) -> Style {
        Style::new().fg(self.palette().muted.at(self.depth))
    }

    /// The accent, for the things the eye should land on.
    #[must_use]
    pub fn accent(self) -> Style {
        Style::new().fg(self.palette().accent.at(self.depth))
    }

    /// Pane borders and rules.
    #[must_use]
    pub fn border(self) -> Style {
        Style::new().fg(self.palette().border.at(self.depth))
    }

    /// A column heading or a section title.
    #[must_use]
    pub fn heading(self) -> Style {
        self.muted().add_modifier(Modifier::BOLD)
    }

    /// The background of the top and bottom strips and of a date heading.
    #[must_use]
    pub fn surface(self) -> Style {
        self.shaded(self.palette().surface)
    }

    /// The background of every other task in the list.
    #[must_use]
    pub fn stripe(self) -> Style {
        self.shaded(self.palette().stripe)
    }

    /// The background of the column headings.
    #[must_use]
    pub fn panel(self) -> Style {
        self.shaded(self.palette().panel)
    }

    /// A form field's value, marked while it has the keyboard.
    #[must_use]
    pub fn field(self, focused: bool) -> Style {
        match (focused, self.paints()) {
            (true, true) => self.shaded(self.palette().field),
            (true, false) => self.text().add_modifier(Modifier::UNDERLINED),
            (false, _) => self.surface(),
        }
    }

    /// The selected row, for the whole row: every span on it takes this one colour.
    ///
    /// A row's own colours -- a red date, a label -- were kept on the bar until 1.3, and
    /// some of them could barely be read there. One colour of text on one colour of bar is
    /// a pair that can be checked, and is.
    #[must_use]
    pub fn selected(self, focused: bool) -> Style {
        if !self.has_colour() {
            return Style::new().add_modifier(if focused {
                Modifier::REVERSED
            } else {
                Modifier::BOLD
            });
        }
        let p = self.palette();
        if focused {
            Style::new()
                .bg(p.accent.at(self.depth))
                .fg(p.page.at(self.depth))
                .add_modifier(Modifier::BOLD)
        } else {
            // Visible, so the user can see where Tab will land them, but plainly quieter
            // than the pane they are driving.
            Style::new()
                .bg(p.panel.at(self.depth))
                .fg(p.ink.at(self.depth))
        }
    }

    /// A pane's border or headings, accented while it has focus.
    ///
    /// The selected row answers "where am I", but not while a pane is empty or its
    /// selection is scrolled out of sight. This answers "which pane am I driving" on its
    /// own, which is the question Tab raises.
    #[must_use]
    pub fn pane(self, focused: bool) -> Style {
        if focused {
            Style::new().fg(self.palette().accent.at(self.depth))
        } else {
            self.border()
        }
    }

    /// A pane's title.
    #[must_use]
    pub fn title(self, focused: bool) -> Style {
        // An explicit reset, or the title would take the colour of the border under it.
        let style = if focused {
            self.accent()
        } else {
            Style::new().fg(Color::Reset)
        };
        style.add_modifier(Modifier::BOLD)
    }

    /// A completed task.
    #[must_use]
    pub fn done(self) -> Style {
        self.muted().add_modifier(Modifier::CROSSED_OUT)
    }

    /// Something went wrong.
    #[must_use]
    pub fn error(self) -> Style {
        Style::new().fg(self.palette().overdue.at(self.depth))
    }

    /// Something the user should notice.
    #[must_use]
    pub fn warning(self) -> Style {
        Style::new().fg(self.palette().soon.at(self.depth))
    }

    /// Something worked.
    #[must_use]
    pub fn ok(self) -> Style {
        Style::new().fg(self.palette().ok.at(self.depth))
    }

    /// How a priority reads.
    ///
    /// Vikunja only draws attention from 3 upwards, and so does tui-do: colouring "low"
    /// spends the user's attention on the tasks that least deserve it.
    #[must_use]
    pub fn priority(self, priority: i64) -> Style {
        match priority {
            5 => self.error().add_modifier(Modifier::BOLD),
            4 => self.error(),
            3 => self.warning(),
            _ => self.muted(),
        }
    }

    /// How a due date reads, relative to `now`: the colour of the group it is listed under.
    #[must_use]
    pub fn due(self, due: Option<jiff::Timestamp>, done: bool, now: &ZonedTime) -> Style {
        match DueGroup::of(due, now) {
            DueGroup::None => self.muted(),
            _ if done => self.muted(),
            DueGroup::Overdue => self.error(),
            DueGroup::Today => self.warning(),
            DueGroup::Week | DueGroup::Later => self.text(),
        }
    }

    /// The heading of a group of due dates.
    #[must_use]
    pub fn group(self, group: DueGroup) -> Style {
        match group {
            DueGroup::Overdue => self.error(),
            DueGroup::Today => self.warning(),
            DueGroup::Week => self.accent(),
            DueGroup::Later | DueGroup::None => self.muted(),
        }
        .add_modifier(Modifier::BOLD)
    }

    /// The dot in front of a label's name, in the colour the server gave it.
    ///
    /// Moved towards the text colour until it shows on the page, so a pale yellow label is
    /// not a blank on white.
    #[must_use]
    pub fn label(self, hex: &str) -> Style {
        let Some(mut rgb) = parse_hex(hex) else {
            return self.accent();
        };
        if !self.has_colour() {
            return self.text();
        }
        let p = self.palette();
        let nearer = |from: u8, to: u8| ((u16::from(from) * 4 + u16::from(to)) / 5) as u8;
        for _ in 0..20 {
            if contrast(rgb, p.page.rgb) >= 3.0 {
                break;
            }
            let ink = p.ink.rgb;
            rgb = (
                nearer(rgb.0, ink.0),
                nearer(rgb.1, ink.1),
                nearer(rgb.2, ink.2),
            );
        }
        // Sixteen colours cannot say which label this is, so there the dot is only a dot.
        Style::new().fg(Shade::new(rgb, p.accent.ansi).at(self.depth))
    }
}

/// The colour names the label form takes, and the six digits each one is on the wire.
///
/// Vikunja stores hex and nothing else, so these are a *typing* convenience and never a
/// storage format: a name is resolved before the value leaves the form, and what reaches
/// the server, the store and the undo stack is the code on the right. Nothing downstream
/// knows a name was involved, which is what keeps a label made here and one made in the
/// web UI the same object.
///
/// Eight, deliberately. The point is to be shorter than the list of colours a person can
/// hold in their head, not to be a palette: a ninth entry is another name to remember and
/// another row the hint cannot fit. Anything outside them is still typeable as hex.
///
/// The codes are the flat-UI set, picked to be distinguishable at a glance in a terminal.
pub const COLOUR_NAMES: [(&str, &str); 8] = [
    ("red", "e05454"),
    ("orange", "e67e22"),
    ("yellow", "f1c40f"),
    ("green", "27ae60"),
    ("blue", "3498db"),
    ("purple", "9b59b6"),
    ("pink", "e84393"),
    ("grey", "95a5a6"),
];

/// The hex `name` stands for, if it stands for one.
///
/// Case-insensitive and ASCII-only, the same fold the rest of the codebase uses for label
/// titles -- one rule about what counts as the same word, not two.
///
/// Two names are not in [`COLOUR_NAMES`] on purpose. `gray` is the same colour as `grey`
/// and a spelling nobody should have to guess, and `none` answers the empty string, which
/// is how "let the interface pick" is already spelled everywhere else. Neither is listed
/// in the hint, because a list is for choosing from and these are for forgiving.
#[must_use]
pub fn named_colour(name: &str) -> Option<&'static str> {
    let name = name.trim();
    if name.eq_ignore_ascii_case("none") {
        return Some("");
    }
    // Resolved *through* `grey` rather than carrying a second copy of the code, so the
    // two spellings cannot be edited apart.
    let name = if name.eq_ignore_ascii_case("gray") {
        "grey"
    } else {
        name
    };
    COLOUR_NAMES
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, hex)| *hex)
}

/// Six hex digits, with or without the leading `#`. Vikunja omits it.
#[must_use]
pub fn parse_hex(hex: &str) -> Option<(u8, u8, u8)> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let component = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok();
    Some((component(0)?, component(2)?, component(4)?))
}

/// The WCAG contrast ratio between two colours: 1 is none, 4.5 is comfortable text.
fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let light = |(r, g, b): (u8, u8, u8)| {
        let channel = |value: u8| {
            let value = f64::from(value) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b) + 0.05
    };
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::test_clock::{here, now};

    #[test]
    fn no_colour_means_no_colour() {
        let theme = Theme::new(ColorDepth::None);
        assert_eq!(theme.error().fg, Some(Color::Reset));
        assert_eq!(theme.label("e05454"), theme.text());
    }

    #[test]
    fn a_shallow_terminal_gets_an_ansi_name_not_an_rgb_triple() {
        assert_eq!(Theme::new(ColorDepth::Ansi16).error().fg, Some(Color::Red));
        assert!(matches!(
            Theme::new(ColorDepth::Ansi256).error().fg,
            Some(Color::Indexed(_))
        ));
        assert_eq!(
            Theme::new(ColorDepth::TrueColor).error().fg,
            Some(Color::Rgb(255, 142, 132))
        );
    }

    #[test]
    fn a_near_grey_maps_to_the_grey_ramp_rather_than_a_tinted_cube_colour() {
        // 232..=255 is the greyscale ramp; 16..=231 is the colour cube.
        assert!((232..=255).contains(&index_for((122, 128, 140))));
        assert!((16..=231).contains(&index_for((224, 84, 84))));
    }

    #[test]
    fn a_hex_colour_survives_the_missing_hash_and_a_bad_one_falls_back() {
        assert_eq!(parse_hex("e05454"), Some((224, 84, 84)));
        assert_eq!(parse_hex("#e05454"), Some((224, 84, 84)));
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("nonsense"), None);

        let theme = Theme::new(ColorDepth::TrueColor);
        assert_eq!(theme.label(""), theme.accent());
    }

    #[test]
    fn every_label_colour_shows_on_every_page() {
        for (mode, colors) in painted() {
            let theme = Theme::new(ColorDepth::TrueColor)
                .with_mode(mode)
                .with_colors(colors);
            for hex in ["ffffff", "ffee55", "000000", "1d3f8f", "95a5a6"] {
                let Some(Color::Rgb(r, g, b)) = theme.label(hex).fg else {
                    panic!("{hex} has no colour");
                };
                assert!(
                    contrast((r, g, b), theme.palette().page.rgb) >= 3.0,
                    "{hex}"
                );
            }
        }
        // One that already shows is left as the server gave it.
        let dark = Theme::new(ColorDepth::TrueColor);
        assert_eq!(dark.label("ffee55").fg, Some(Color::Rgb(255, 238, 85)));
    }

    #[test]
    fn a_due_date_reads_by_how_soon_it_is_and_a_done_task_stops_shouting() {
        let theme = Theme::new(ColorDepth::TrueColor);
        let yesterday = now() - jiff::SignedDuration::from_hours(24);
        let later_today = now() + jiff::SignedDuration::from_mins(1);
        let next_month = now() + jiff::SignedDuration::from_hours(24 * 30);

        assert_eq!(theme.due(Some(yesterday), false, &here()), theme.error());
        assert_eq!(
            theme.due(Some(later_today), false, &here()),
            theme.warning()
        );
        assert_eq!(theme.due(Some(next_month), false, &here()), theme.text());
        assert_eq!(theme.due(None, false, &here()), theme.muted());

        // An overdue task that is finished is not overdue.
        assert_eq!(theme.due(Some(yesterday), true, &here()), theme.muted());
    }

    #[test]
    fn only_the_priorities_worth_noticing_are_coloured() {
        let theme = Theme::new(ColorDepth::TrueColor);
        assert_eq!(theme.priority(0), theme.muted());
        assert_eq!(theme.priority(2), theme.muted());
        assert_ne!(theme.priority(3), theme.muted());
        assert_ne!(theme.priority(5), theme.priority(4));
    }

    fn painted() -> impl Iterator<Item = (Mode, ColorSet)> {
        [Mode::Light, Mode::Dark].into_iter().flat_map(|mode| {
            [ColorSet::Blue, ColorSet::Green, ColorSet::Calm].map(|colors| (mode, colors))
        })
    }

    #[test]
    fn every_text_colour_reads_on_every_background_it_is_drawn_on() {
        for (mode, colors) in painted() {
            let theme = Theme::default().with_mode(mode).with_colors(colors);
            let p = theme.palette();
            let mut pairs = vec![(p.page, p.accent), (p.ink, p.field), (p.ink, p.panel)];
            for text in [p.ink, p.accent, p.muted, p.overdue, p.soon, p.ok] {
                pairs.extend([(text, p.page), (text, p.stripe), (text, p.surface)]);
            }
            for (text, on) in pairs {
                let ratio = contrast(text.rgb, on.rgb);
                assert!(
                    ratio >= 4.5,
                    "{mode:?} {colors:?}: {text:?} on {on:?} is {ratio:.1}"
                );
            }
        }
    }

    #[test]
    fn every_strip_stands_out_from_the_page_and_from_the_other_strips() {
        for (mode, colors) in painted() {
            let theme = Theme::default().with_mode(mode).with_colors(colors);
            let p = theme.palette();
            for (strip, on, least) in [
                (p.stripe, p.page, 1.08),
                (p.surface, p.stripe, 1.12),
                (p.surface, p.page, 1.2),
                (p.panel, p.surface, 1.15),
                (p.field, p.surface, 1.25),
            ] {
                let ratio = contrast(strip.rgb, on.rgb);
                assert!(ratio >= least, "{mode:?} {colors:?}: {strip:?} on {on:?}");
            }
        }
    }

    #[test]
    fn strips_are_shaded_only_on_a_background_tui_do_paints() {
        let theme = Theme::new(ColorDepth::TrueColor);
        assert_eq!(theme.surface(), Style::new());
        assert_eq!(theme.panel(), Style::new());
        assert!(theme.with_mode(Mode::Dark).surface().bg.is_some());
    }

    #[test]
    fn a_colour_set_survives_being_remembered_and_three_presses_come_back_round() {
        for colors in [ColorSet::Blue, ColorSet::Green, ColorSet::Calm] {
            assert_eq!(ColorSet::parse(colors.as_str()), colors);
            assert_eq!(colors.next().next().next(), colors);
        }
        assert_eq!(ColorSet::parse("neon"), ColorSet::Blue);
    }

    #[test]
    fn a_mode_survives_being_remembered_and_three_presses_come_back_round() {
        for mode in [Mode::Terminal, Mode::Light, Mode::Dark] {
            assert_eq!(Mode::parse(mode.as_str()), mode);
            assert_eq!(mode.next().next().next(), mode);
        }
        assert_eq!(Mode::parse("sepia"), Mode::Terminal);
    }
}
