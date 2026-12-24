//! Vikunja's quick-add magic.
//!
//! One line of text becomes a task:
//!
//! ```text
//! Renew the domain *admin +Infra !3 due friday at 9am every 12 months
//! ```
//!
//! `*` is a label, `@` an assignee, `+` a project, `!1`–`!5` a priority; dates are
//! phrases (`due friday`, `start monday`, `in 3 days`, `eom`); `every N units` repeats.
//! Values with spaces are quoted or bracketed: `*"needs review"`, `+[Home Renovation]`.
//!
//! Tokens may appear anywhere in the line. Labels, projects, users, priorities and repeats
//! leave the title wherever they are. A date is always read, but leaves the title only
//! when nothing follows it except whitespace, punctuation and other tokens; anywhere else
//! it stays exactly as typed. The rule is `ends_the_line`.
//!
//! Written against Vikunja's documented syntax rather than ported from cria, whose
//! version has three problems worth not reproducing: it prints debug output on `stdout`
//! from inside a TUI, it scrapes dates with a regex that swallows the rest of the title,
//! and it stamps naive local times as UTC so every date is off by the machine's offset.
//!
//! [`parse`] is pure and takes `now` as an argument. Nothing here reads the clock, which
//! is what lets the tests pin exact instants.
//!
//! [`Parsed::summary`] says back what a line will create, and [`Parsed::canonical`] how it
//! is best written; `tui-do add --dry-run` prints both.

mod dates;
mod echo;
mod words;

use std::ops::Range;

use jiff::ZonedDateTime;

pub use dates::{DateField, Unit};
pub use echo::name_token;

/// How often a task repeats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    /// How many of `unit` between occurrences.
    pub every: u32,

    /// The unit.
    pub unit: Unit,
}

impl Repeat {
    /// The interval in seconds, for Vikunja's `repeat_after`.
    #[must_use]
    pub fn seconds(self) -> i64 {
        i64::from(self.every) * self.unit.seconds()
    }

    /// Whether this should be sent as `repeat_mode: monthly` instead of an interval.
    ///
    /// A month is not a fixed number of seconds, and Vikunja has a mode that says so.
    #[must_use]
    pub fn is_monthly(self) -> bool {
        self.unit == Unit::Month && self.every == 1
    }
}

/// What a piece of the input turned into, for syntax highlighting as the user types.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// A `*label`.
    Label,
    /// An `@assignee`.
    Assignee,
    /// A `+project`.
    Project,
    /// A `!1`-`!5`.
    Priority,
    /// A due-date phrase.
    DueDate,
    /// A start-date phrase.
    StartDate,
    /// An `every N units` phrase.
    Repeat,
}

/// A recognised span of the input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    /// What it was recognised as.
    pub kind: TokenKind,

    /// Where it sits in the input, in bytes.
    pub range: Range<usize>,
}

/// The result of reading one line of quick-add input.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Parsed {
    /// The title, with every recognised token removed -- except a date that something
    /// else follows, which stays where it was typed. See [`ends_the_line`].
    pub title: String,

    /// Label titles, in the order given.
    pub labels: Vec<String>,

    /// Assignee usernames, in the order given.
    pub assignees: Vec<String>,

    /// Project title, if one was named.
    pub project: Option<String>,

    /// Priority, 1 to 5.
    pub priority: Option<u8>,

    /// When the task is due.
    pub due_date: Option<jiff::Timestamp>,

    /// When work should start.
    pub start_date: Option<jiff::Timestamp>,

    /// How often it repeats.
    pub repeat: Option<Repeat>,

    /// Every recognised span, in input order.
    ///
    /// The quick-add modal highlights these live, so the user can see what tui-do
    /// understood before committing to it.
    pub tokens: Vec<Token>,
}

/// The longest title Vikunja accepts, in characters (Unicode scalar values, not bytes).
///
/// Measured on dev 2026-11-09: 1,000 `a`s and 1,000 `日`s are taken, 1,001 `a`s answer
/// `412`, code `2002`, "The task title may be at most 1000 characters long."
pub const TITLE_MAX_CHARS: usize = 1_000;

/// The longest repeat interval Vikunja accepts, in seconds: ten years of 365 days.
///
/// Measured on dev 2026-11-09: 315,360,000 is taken, 315,360,001 answers `400`, code
/// `4029`, "The task repeat interval must be between 0 and 315360000 seconds (10 years)."
pub const REPEAT_MAX_SECONDS: i64 = 315_360_000;

/// The years a date may fall in, in UTC, for Vikunja to keep it.
///
/// Found by the 2026-11-09 smoke test: `due 0001-01-01` and `due 9999-12-31` were both
/// accepted and the server ended up with no due date. The year 1 is Go's zero time,
/// which Vikunja reads as unset, and 23:59 on 9999-12-31 anywhere west of UTC is in the
/// year 10000 once converted, past what a four-digit year can hold.
pub const DATE_YEARS: std::ops::RangeInclusive<i16> = 2..=9998;

/// Why Vikunja could not store `at` as the `name` date, if it could not ([`DATE_YEARS`]).
///
/// Shared by quick add and by every field that sets a date on its own -- the edit form's
/// Due and the `d` prompt -- so the three cannot disagree about what the server keeps.
#[must_use]
pub fn date_refusal(name: &str, at: jiff::Timestamp) -> Option<String> {
    let year = at.to_zoned_datetime(jiff::tz::TimeZone::UTC).year();
    (!DATE_YEARS.contains(&year)).then(|| {
        format!(
            "the {name} date falls in the year {year} in UTC, and Vikunja keeps only dates \
             between the years {} and {}",
            DATE_YEARS.start(),
            DATE_YEARS.end()
        )
    })
}

impl Parsed {
    /// Why the server would refuse this task, if it is known to: a title or a repeat over
    /// Vikunja's limits, or a date it cannot store ([`DATE_YEARS`]).
    ///
    /// Checked before anything is queued (BUG-35). A refused create is rolled back, so a
    /// line that breaks a limit would otherwise be accepted locally, sent, and lost, and
    /// `--dry-run` would have promised it.
    #[must_use]
    pub fn server_refusal(&self) -> Option<String> {
        let length = self.title.chars().count();
        if length > TITLE_MAX_CHARS {
            return Some(format!(
                "the title is {length} characters long, and Vikunja takes at most \
                 {TITLE_MAX_CHARS}"
            ));
        }
        if let Some(repeat) = self.repeat {
            if repeat.seconds() > REPEAT_MAX_SECONDS {
                return Some(format!(
                    "`{}` repeats less often than once in 10 years, the longest interval \
                     Vikunja takes",
                    repeat.phrase()
                ));
            }
        }
        [("due", self.due_date), ("start", self.start_date)]
            .into_iter()
            .find_map(|(name, at)| at.and_then(|at| date_refusal(name, at)))
    }

    /// Whether anything at all was recognised beyond a plain title.
    #[must_use]
    pub fn has_magic(&self) -> bool {
        !self.tokens.is_empty()
    }
}

/// Read one line of quick-add input.
///
/// `now` supplies both the current instant and the timezone relative dates resolve
/// against, so the runtime passes its clock in the machine's zone and
/// tests pass whatever zone they like.
pub fn parse(input: &str, now: &ZonedDateTime) -> Parsed {
    parse_keeping(input, now, &[])
}

/// Read one line as [`parse`] does, except that a `*label` named in `kept` is not a label:
/// it stays in the title exactly as typed, and is not in [`Parsed::labels`].
///
/// For a label that is left off the task because no such label exists. Taking its text
/// out of the title and then dropping it lost the words: `*needs review` was saved as
/// `review`. Names are compared ignoring ASCII case, the fold the label lookup uses, so
/// every spelling of an unknown name stays.
///
/// A kept label is still not read as a date or a repeat, and it does not keep a date in
/// the title that would have left it (see [`ends_the_line`]): only the label's own text
/// stays, so whether a label exists changes nothing else about the task.
pub fn parse_keeping(input: &str, now: &ZonedDateTime, kept: &[String]) -> Parsed {
    parse_kept(
        input,
        now,
        Kept {
            labels: kept,
            users: &[],
        },
    )
}

/// Names a line is read with as plain text rather than as tokens, because they were left
/// off the task: a `*label` that does not exist, or an `@user` nobody here has seen.
#[derive(Debug, Clone, Copy, Default)]
pub struct Kept<'a> {
    /// `*label` names to keep in the title.
    pub labels: &'a [String],
    /// `@user` names to keep in the title.
    pub users: &'a [String],
}

impl Kept<'_> {
    /// Whether nothing is kept, so the line reads exactly as [`parse`] reads it.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty() && self.users.is_empty()
    }
}

/// Whether `value` is one of `names`, ignoring ASCII case as the lookups do.
fn is_kept(names: &[String], value: &str) -> bool {
    names
        .iter()
        .any(|name| name.trim().eq_ignore_ascii_case(value.trim()))
}

/// Read one line as [`parse_keeping`] does, for unknown users as well as labels: every
/// name in `kept` stays in the title exactly as typed. An unknown `@user` used to be taken
/// out and then left off, so `call @mom about rent` was saved as `call about rent`.
pub fn parse_kept(input: &str, now: &ZonedDateTime, kept: Kept<'_>) -> Parsed {
    let mut parsed = Parsed::default();
    let mut consumed: Vec<Range<usize>> = Vec::new();
    // Kept labels: in the title, but no more a reason to keep a date there than a label.
    let mut passed: Vec<Range<usize>> = Vec::new();

    let all_words = words::split(input);

    // Prefixed tokens first: they are unambiguous, and removing them keeps a label like
    // *tomorrow from being read as a date.
    let mut remaining = Vec::new();
    for word in all_words {
        match prefixed(&word.text) {
            Some((kind, value)) if !value.is_empty() => {
                let range = word.range.clone();
                match kind {
                    // Neither consumed nor offered to the date reader: text, as typed.
                    TokenKind::Label if is_kept(kept.labels, &value) => {
                        passed.push(range);
                        continue;
                    }
                    TokenKind::Assignee if is_kept(kept.users, &value) => {
                        passed.push(range);
                        continue;
                    }
                    TokenKind::Label => parsed.labels.push(value),
                    TokenKind::Assignee => parsed.assignees.push(value),
                    // Last project wins: retyping one should correct it, not be ignored.
                    TokenKind::Project => parsed.project = Some(value),
                    TokenKind::Priority => match value.parse::<u8>() {
                        Ok(priority @ 1..=5) => parsed.priority = Some(priority),
                        // `!` followed by anything else is ordinary punctuation.
                        _ => {
                            remaining.push(word);
                            continue;
                        }
                    },
                    _ => {}
                }
                parsed.tokens.push(Token {
                    kind,
                    range: range.clone(),
                });
                consumed.push(range);
            }
            _ => remaining.push(word),
        }
    }

    // `every N units`, before dates, so "every 2 weeks" is not read as a date phrase.
    if let Some((repeat, range, used)) = repeat_phrase(&remaining) {
        parsed.repeat = Some(repeat);
        parsed.tokens.push(Token {
            kind: TokenKind::Repeat,
            range: range.clone(),
        });
        consumed.extend(around(range, &passed));
        remaining.retain(|w| !used.contains(&w.range.start));
    }

    let dates = dates::find(&remaining, now, dates::Keyword::Absent);
    for date in &dates {
        match date.field {
            DateField::Due => parsed.due_date = Some(date.at),
            DateField::Start => parsed.start_date = Some(date.at),
        }
        parsed.tokens.push(Token {
            kind: match date.field {
                DateField::Due => TokenKind::DueDate,
                DateField::Start => TokenKind::StartDate,
            },
            range: date.range.clone(),
        });
    }

    // A date leaves the title only from the end (BUG-29). Judged last to first, so that
    // of two dates at the end, the later one being removed lets the earlier one go too.
    for date in dates.iter().rev() {
        let skipped: Vec<Range<usize>> = consumed.iter().chain(&passed).cloned().collect();
        if ends_the_line(input, date.range.end, &skipped) {
            consumed.extend(around(date.range.clone(), &passed));
        }
    }

    parsed.tokens.sort_by_key(|t| t.range.start);
    parsed.title = words::remove_ranges(input, &consumed);
    parsed
}

/// `range` with every `kept` range inside it cut out.
///
/// Phrases are matched over the words left once prefixed tokens are taken out, so a date
/// or repeat phrase can run across a kept `*label` or `@user`: `due *family tomorrow`. The
/// phrase still leaves the title; the kept word inside it does not, so it stays as typed
/// exactly as it would beside the phrase, and whether the label exists changes nothing
/// else about the task.
fn around(range: Range<usize>, kept: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut inside: Vec<&Range<usize>> = kept
        .iter()
        .filter(|k| k.start >= range.start && k.end <= range.end)
        .collect();
    inside.sort_by_key(|k| k.start);
    let mut pieces = Vec::new();
    let mut cursor = range.start;
    for k in inside {
        if k.start > cursor {
            pieces.push(cursor..k.start);
        }
        cursor = cursor.max(k.end);
    }
    if cursor < range.end {
        pieces.push(cursor..range.end);
    }
    pieces
}

/// Whether nothing meaningful follows byte `from` of `input`, so a date ending there may
/// be taken out of the title.
///
/// What may follow: whitespace, punctuation, and text inside `removed` -- the tokens that
/// leave the title wherever they are (`*label`, `+project`, `@user`, `!N`, a repeat) and
/// any later date that already qualified. Anything else -- a letter, a digit, an emoji --
/// means the date is part of a sentence, and it stays in the title exactly as typed, keyword and all:
/// cutting it out of the middle left `goto the Azores on Is that the date?` (BUG-29).
///
/// Only what *follows* is looked at. Punctuation the date's own last word carries
/// (`tomorrow.`) is inside its range and goes with it; punctuation before it belongs to
/// the text before it, and stays.
fn ends_the_line(input: &str, from: usize, removed: &[Range<usize>]) -> bool {
    input[from..].char_indices().all(|(offset, ch)| {
        let at = from + offset;
        removed.iter().any(|range| range.contains(&at)) || ch.is_whitespace() || is_trailing(ch)
    })
}

/// Punctuation that can end a line without being something the user meant to keep a date
/// in front of.
///
/// Beyond ASCII: closing quotes, an ellipsis and dashes, which end a phrase. Opening marks
/// (`“`, `«`, `¿`) are deliberately not, since they start text that follows.
fn is_trailing(ch: char) -> bool {
    ch.is_ascii_punctuation() || matches!(ch, '…' | '–' | '—' | '’' | '”' | '»')
}

/// Read a field that holds nothing but a due date, such as the edit form's Due.
///
/// Understands everything [`parse`] does, and also a bare `27.8` or `27/08` with no `due`
/// in front of it: in a sentence those need the keyword, because they read as well as a
/// decimal or a fraction, but in a date field a date is the only thing they can be.
#[must_use]
pub fn parse_due(input: &str, now: &ZonedDateTime) -> Option<jiff::Timestamp> {
    dates::find(&words::split(input), now, dates::Keyword::Given)
        .into_iter()
        .rev()
        .find(|found| found.field == DateField::Due)
        .map(|found| found.at)
}

/// [`parse_due`], for a field that holds a start date, which begins its day.
#[must_use]
pub fn parse_start(input: &str, now: &ZonedDateTime) -> Option<jiff::Timestamp> {
    dates::find(
        &words::split(&format!("start {input}")),
        now,
        dates::Keyword::Given,
    )
    .into_iter()
    .rev()
    .find(|found| found.field == DateField::Start)
    .map(|found| found.at)
}

/// A stored due date as the text a field that edits it starts with, which is what
/// [`parse_due`] reads back: the edit form's Due and the `d` prompt (BUG-30).
///
/// In `now`'s zone, because the field is read back in it: formatting the UTC instant
/// showed the next day for a 23:59 due date anywhere west of UTC. ISO `2027-03-10`,
/// because a four-digit year parses with or without `due` in front and cannot be read
/// day-first or month-first. A time other than [`DateField::Due`]'s default is shown as
/// `2027-03-10 at 14:00`, so retyping only the day keeps the hour.
///
/// It round-trips to the minute with one exception: the second reading of a repeated
/// hour. `2027-11-07 at 01:30` in New York names two instants, and [`parse_due`] takes
/// the earlier (BUG-20), so a prefill of the EST 01:30 reads back as the EDT one. A field
/// left untouched is never parsed, so that only matters when it is retyped, and the
/// parser has no syntax for an offset to disambiguate it with.
#[must_use]
pub fn due_text(due: Option<jiff::Timestamp>, now: &ZonedDateTime) -> String {
    date_text(DateField::Due, due, now)
}

/// [`due_text`] for a start date, which [`parse_start`] reads back.
#[must_use]
pub fn start_text(start: Option<jiff::Timestamp>, now: &ZonedDateTime) -> String {
    date_text(DateField::Start, start, now)
}

fn date_text(field: DateField, at: Option<jiff::Timestamp>, now: &ZonedDateTime) -> String {
    let Some(at) = at else {
        return String::new();
    };
    let local = at.to_zoned_datetime(now.time_zone().clone());
    if (local.hour(), local.minute()) == field.default_time() {
        local.strftime("%Y-%m-%d").to_string()
    } else {
        local.strftime("%Y-%m-%d at %H:%M").to_string()
    }
}

/// Split a `*label`, `@assignee`, `+project` or `!3` into its kind and value.
///
/// Quoted and bracketed forms carry values with spaces. They are recognised here on a
/// whole word, so `2*3` and `a@b` stay in the title: a magic token has to start one.
fn prefixed(word: &str) -> Option<(TokenKind, String)> {
    let mut chars = word.chars();
    let kind = match chars.next()? {
        '*' => TokenKind::Label,
        '@' => TokenKind::Assignee,
        '+' => TokenKind::Project,
        '!' => TokenKind::Priority,
        _ => return None,
    };
    Some((kind, value_of(chars.as_str())))
}

/// A token's value from what follows its sigil.
///
/// Quoted or bracketed, everything inside. Otherwise without the punctuation that ends a
/// sentence, which [`words::Word::trimmed`] reads keywords without: `*groceries.` at the
/// end of a line was a label called `groceries.`. The punctuation still leaves the title
/// with the token, as a date's does.
fn value_of(rest: &str) -> String {
    let inner = unquote(rest);
    if inner != rest {
        return inner;
    }
    rest.trim_end_matches(words::TRAILING).to_string()
}

/// Strip a matched pair of quotes or brackets.
fn unquote(value: &str) -> String {
    for (open, close) in [('"', '"'), ('\'', '\''), ('[', ']'), ('(', ')')] {
        if let Some(inner) = value.strip_prefix(open).and_then(|v| v.strip_suffix(close)) {
            return inner.to_string();
        }
    }
    value.to_string()
}

/// Recognise `every 2 weeks`, `every week`, `every 3 days`.
///
/// Every `every` is tried and the last one that forms a phrase wins. Only the first used to
/// be, so an ordinary `every` earlier in the line hid the real repeat: `Check every box
/// every week` had none. The last, because that is where the recommended form puts it,
/// and an `every` in the title then cannot take its place.
fn repeat_phrase(words: &[words::Word]) -> Option<(Repeat, Range<usize>, Vec<usize>)> {
    (0..words.len())
        .rev()
        .filter(|&start| words[start].is("every"))
        .find_map(|start| repeat_at(words, start))
}

/// The repeat phrase starting with the `every` at `start`, if one does.
fn repeat_at(words: &[words::Word], start: usize) -> Option<(Repeat, Range<usize>, Vec<usize>)> {
    let next = words.get(start + 1)?;

    // `every week`
    if let Some(unit) = dates::unit(next.trimmed()) {
        return Some((
            Repeat { every: 1, unit },
            words[start].range.start..next.range.end,
            vec![words[start].range.start, next.range.start],
        ));
    }

    // `every 2 weeks`
    let every = next.trimmed().parse::<u32>().ok().filter(|&n| n > 0)?;
    let unit_word = words.get(start + 2)?;
    let unit = dates::unit(unit_word.trimmed())?;
    Some((
        Repeat { every, unit },
        words[start].range.start..unit_word.range.end,
        vec![
            words[start].range.start,
            next.range.start,
            unit_word.range.start,
        ],
    ))
}

/// New York's rules, for the daylight-saving tests here and in the submodules.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
fn new_york() -> jiff::tz::TimeZone {
    jiff::tz::TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Wednesday 2026-08-26 10:00, five hours behind UTC.
    fn now() -> jiff::ZonedDateTime {
        "2026-08-26T10:00:00-05:00[-05:00]"
            .parse::<jiff::ZonedDateTime>()
            .unwrap()
    }

    fn p(input: &str) -> Parsed {
        parse(input, &now())
    }

    fn local(at: Option<jiff::Timestamp>) -> String {
        at.map(|d| {
            d.to_zoned_datetime(now().time_zone().clone())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "none".to_string())
    }

    /// Thursday 2026-11-05 22:30, five hours behind UTC: late enough in the day that an
    /// hour count crosses midnight.
    fn evening() -> crate::ZonedTime {
        "2026-11-05T22:30:00-05:00[-05:00]"
            .parse::<jiff::ZonedDateTime>()
            .unwrap()
    }

    /// `at` on `evening()`'s wall clock.
    fn on_evening(at: Option<jiff::Timestamp>) -> String {
        at.map(|d| {
            d.to_zoned_datetime(evening().time_zone().clone())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "none".to_string())
    }

    #[test]
    fn a_kept_word_inside_a_phrase_stays_in_the_title() {
        // The phrase was matched over the words left once prefixed tokens were taken out,
        // so its byte range ran across the kept `*family` and cut it from the title with
        // the phrase: both lines were saved as just the words before it.
        let clock = evening();
        let family = vec!["family".to_string()];
        let labels = Kept {
            labels: &family,
            users: &[],
        };
        let users = Kept {
            labels: &[],
            users: &family,
        };

        let parsed = parse_kept("Call mom due *family tomorrow", &clock, labels);
        assert_eq!(parsed.title, "Call mom *family");
        assert_eq!(on_evening(parsed.due_date), "2026-11-06 23:59");
        assert!(parsed.labels.is_empty());

        let parsed = parse_kept("Water plants every *family week", &clock, labels);
        assert_eq!(parsed.title, "Water plants *family");
        assert_eq!(
            parsed.repeat,
            Some(Repeat {
                every: 1,
                unit: Unit::Week
            })
        );

        // An unknown `@user` is kept the same way.
        let parsed = parse_kept("Call mom due @family tomorrow", &clock, users);
        assert_eq!(parsed.title, "Call mom @family");
        assert_eq!(on_evening(parsed.due_date), "2026-11-06 23:59");

        // Mid-sentence the date stays whole, and the kept word inside it with it.
        let parsed = parse_kept("due *family tomorrow buy milk", &clock, labels);
        assert_eq!(parsed.title, "due *family tomorrow buy milk");

        // So whether the label exists changes nothing but the label: a known one leaves
        // with the phrase it sits in, and the task is otherwise the same.
        let parsed = parse("Call mom due *family tomorrow", &clock);
        assert_eq!(parsed.title, "Call mom");
        assert_eq!(parsed.labels, vec!["family"]);
        assert_eq!(on_evening(parsed.due_date), "2026-11-06 23:59");
        let parsed = parse("Water plants every *family week", &clock);
        assert_eq!(parsed.title, "Water plants");
        assert_eq!(parsed.labels, vec!["family"]);
        assert!(parsed.repeat.is_some());
    }

    #[test]
    fn a_weekday_abbreviation_needs_a_keyword() {
        // `sun`, `sat` and `wed` are words, and taken bare they cut the end off a title and
        // set a due date nobody asked for. The mirror of BUG-24's digits rule.
        let clock = evening();
        for input in [
            "Water plants in the sun",
            "the cat sat",
            "get wed",
            "c'mon mon",
            "next sat",
            "this sun",
        ] {
            let parsed = parse(input, &clock);
            assert_eq!(parsed.title, input, "{input:?} lost text to a weekday");
            assert_eq!(on_evening(parsed.due_date), "none", "{input:?}");
            assert!(!parsed.has_magic(), "{input:?}");
        }

        // After `due` or `start` an abbreviation is a weekday. `evening()` is a Thursday.
        for (input, due, start) in [
            ("Water plants due sun", "2026-11-08 23:59", "none"),
            ("Water plants due sat at 9am", "2026-11-07 09:00", "none"),
            ("Water plants due next fri", "2026-11-06 23:59", "none"),
            ("Water plants start mon", "none", "2026-11-09 00:00"),
            ("Water plants start:wed", "none", "2026-11-11 00:00"),
            // A full name needs nothing, in every form the README shows.
            ("Water plants sunday", "2026-11-08 23:59", "none"),
            ("Water plants next friday", "2026-11-06 23:59", "none"),
            ("Water plants due friday", "2026-11-06 23:59", "none"),
        ] {
            let parsed = parse(input, &clock);
            assert_eq!(parsed.title, "Water plants", "{input:?}");
            assert_eq!(on_evening(parsed.due_date), due, "{input:?}");
            assert_eq!(on_evening(parsed.start_date), start, "{input:?}");
        }
    }

    #[test]
    fn in_hours_is_that_many_hours_from_now() {
        // It was always today at 23:59, so at 22:30 `in 30 hours` was due in 89 minutes.
        let clock = evening();
        for (input, due) in [
            ("call in 30 hours", "2026-11-07 04:30"),
            ("call in 1 hour", "2026-11-05 23:30"),
            ("call in 2 hours", "2026-11-06 00:30"),
            ("call due in 48 hours", "2026-11-07 22:30"),
        ] {
            let parsed = parse(input, &clock);
            assert_eq!(parsed.title, "call", "{input:?}");
            assert_eq!(on_evening(parsed.due_date), due, "{input:?}");
        }
        let parsed = parse("call start in 3 hours", &clock);
        assert_eq!(on_evening(parsed.start_date), "2026-11-06 01:30");

        // An exact instant, to the minute, so the canonical line names it and reads back.
        let seconds = "2026-11-05T22:30:41-05:00[-05:00]"
            .parse::<jiff::ZonedDateTime>()
            .unwrap();
        let parsed = parse("call in 30 hours", &seconds);
        assert_eq!(
            parsed.due_date,
            Some("2026-11-07T09:30:00Z".parse::<jiff::Timestamp>().unwrap())
        );
        let line = parsed.canonical(seconds.time_zone());
        assert_eq!(line, "call due 2026-11-07 at 04:30");
        assert!(parse(&line, &seconds).same_fields(&parsed));
    }

    #[test]
    fn the_colon_form_takes_its_time_out_of_the_title() {
        // `at 9am` set the time but was not counted in the phrase, so the whole of it
        // stayed in the title and the canonical line repeated it.
        let clock = evening();
        let parsed = parse("Fix it start:monday at 9am", &clock);
        assert_eq!(parsed.title, "Fix it");
        assert_eq!(on_evening(parsed.start_date), "2026-11-09 09:00");
        assert_eq!(
            parsed.canonical(clock.time_zone()),
            "Fix it start 2026-11-09 at 09:00"
        );
        let token = &parsed.tokens[0];
        assert_eq!(
            &"Fix it start:monday at 9am"[token.range.clone()],
            "start:monday at 9am"
        );

        // Without a time it is one word, as before.
        let parsed = parse("Fix it start:monday", &clock);
        assert_eq!(parsed.title, "Fix it");
        assert_eq!(on_evening(parsed.start_date), "2026-11-09 00:00");
    }

    #[test]
    fn the_last_every_that_forms_a_repeat_is_the_repeat() {
        // Only the first `every` was tried, so an ordinary one earlier in the line hid
        // the real repeat and both stayed in the title.
        let clock = evening();
        let weekly = Some(Repeat {
            every: 1,
            unit: Unit::Week,
        });
        for (input, title) in [
            ("Check every box every week", "Check every box"),
            ("check every room every week", "check every room"),
            ("every day counts every week", "every day counts"),
            ("do it every day every week", "do it every day"),
            ("check every room every week +Home", "check every room"),
        ] {
            let parsed = parse(input, &clock);
            assert_eq!(parsed.repeat, weekly, "{input:?}");
            assert_eq!(parsed.title, title, "{input:?}");
        }

        // An `every` after the repeat that forms nothing does not displace it.
        let parsed = parse("every 2 days check every room", &clock);
        assert_eq!(
            parsed.repeat,
            Some(Repeat {
                every: 2,
                unit: Unit::Day
            })
        );
        assert_eq!(parsed.title, "check every room");
    }

    #[test]
    fn feb_29_without_a_year_is_the_next_one_there_is() {
        // 2026 and 2027 have none, so it was silently not a date and stayed in the title.
        let clock = evening();
        for input in [
            "Leap day due feb 29",
            "Leap day due 29 feb",
            "Leap day due february 29th",
            "Leap day due 29/02",
            "Leap day due 29feb",
            "Leap day feb 29",
        ] {
            let parsed = parse(input, &clock);
            assert_eq!(parsed.title, "Leap day", "{input:?}");
            assert_eq!(on_evening(parsed.due_date), "2028-02-29 23:59", "{input:?}");
        }
        // A day no month has is still not a date.
        let parsed = parse("Odd one due feb 30", &clock);
        assert_eq!(on_evening(parsed.due_date), "none");
        assert_eq!(parsed.title, "Odd one due feb 30");
    }

    #[test]
    fn a_name_does_not_keep_the_sentences_punctuation() {
        // `*groceries.` attached a label called `groceries.`. The punctuation goes with the
        // token, as a date's own does (`call mom tomorrow.` is `call mom`).
        let clock = evening();
        let parsed = parse("Buy milk *groceries.", &clock);
        assert_eq!(parsed.labels, vec!["groceries"]);
        assert_eq!(parsed.title, "Buy milk");

        let parsed = parse("Call @alice, then file it +Admin!", &clock);
        assert_eq!(parsed.assignees, vec!["alice"]);
        assert_eq!(parsed.project.as_deref(), Some("Admin"));
        assert_eq!(parsed.title, "Call then file it");

        let parsed = parse("Ship it !3.", &clock);
        assert_eq!(parsed.priority, Some(3));
        assert_eq!(parsed.title, "Ship it");

        // A quoted or bracketed name keeps everything inside it.
        let parsed = parse(r#"Tag it *"v1." +[Q3?]"#, &clock);
        assert_eq!(parsed.labels, vec!["v1."]);
        assert_eq!(parsed.project.as_deref(), Some("Q3?"));
        assert_eq!(parsed.title, "Tag it");

        // Punctuation and nothing else is not a name, so it stays as text.
        let parsed = parse("Huh *?! +...", &clock);
        assert!(parsed.labels.is_empty());
        assert_eq!(parsed.project, None);
        assert_eq!(parsed.title, "Huh *?! +...");

        // And a name that ends in punctuation is written back in brackets, so it reads
        // back whole.
        let parsed = parse(r#"Tag it *"v1.""#, &clock);
        let line = parsed.canonical(clock.time_zone());
        assert_eq!(line, "Tag it *[v1.]");
        assert!(parse(&line, &clock).same_fields(&parsed));
    }

    #[test]
    fn a_plain_title_stays_a_plain_title() {
        let parsed = p("Buy milk");
        assert_eq!(parsed.title, "Buy milk");
        assert!(!parsed.has_magic());
        assert_eq!(
            parsed,
            Parsed {
                title: "Buy milk".into(),
                ..Parsed::default()
            }
        );
    }

    #[test]
    fn the_documented_example_parses_whole() {
        let parsed = p("Renew the domain *admin +Infra !3 due friday at 9am every 12 months");
        assert_eq!(parsed.title, "Renew the domain");
        assert_eq!(parsed.labels, vec!["admin"]);
        assert_eq!(parsed.project.as_deref(), Some("Infra"));
        assert_eq!(parsed.priority, Some(3));
        assert_eq!(local(parsed.due_date), "2026-08-28 09:00");
        assert_eq!(
            parsed.repeat,
            Some(Repeat {
                every: 12,
                unit: Unit::Month
            })
        );
    }

    #[test]
    fn several_labels_and_assignees_are_kept_in_order() {
        let parsed = p("Review PR *urgent *backend @alice @bob");
        assert_eq!(parsed.labels, vec!["urgent", "backend"]);
        assert_eq!(parsed.assignees, vec!["alice", "bob"]);
        assert_eq!(parsed.title, "Review PR");
    }

    #[test]
    fn a_line_within_the_servers_limits_is_not_refused() {
        // At each limit exactly, which the server takes (BUG-35).
        assert_eq!(p(&"a".repeat(1_000)).server_refusal(), None);
        assert_eq!(p(&"日".repeat(1_000)).server_refusal(), None);
        assert_eq!(p("water the cactus every 10 years").server_refusal(), None);
        assert_eq!(p("buy milk every 2 weeks").server_refusal(), None);
    }

    #[test]
    fn a_line_past_the_servers_limits_is_refused() {
        let long = p(&"a".repeat(1_001)).server_refusal().unwrap();
        assert!(long.contains("1001 characters"), "{long}");
        // Counted in characters, as the server counts them, not in bytes.
        let wide = p(&"日".repeat(1_001)).server_refusal().unwrap();
        assert!(wide.contains("1001 characters"), "{wide}");
        let rare = p("smoke every 1000 years").server_refusal().unwrap();
        assert!(rare.contains("every 1000 years"), "{rare}");
        assert!(p("x every 11 years").server_refusal().is_some());
        assert!(p("x every 122 months").server_refusal().is_some());
        assert_eq!(p("x every 121 months").server_refusal(), None);
    }

    #[test]
    fn a_date_the_server_cannot_store_is_refused() {
        // Found by the 2026-11-09 smoke test: both were reported and the server ended up
        // with no date. Year 1 is Go's zero time, which Vikunja reads as unset, and 23:59
        // on 9999-12-31 at -05:00 is in the year 10000 in UTC.
        let zero = p("party due 0001-01-01").server_refusal().unwrap();
        assert!(zero.contains("due date"), "{zero}");
        assert!(zero.contains("year 1"), "{zero}");
        assert!(zero.contains("between the years 2 and 9998"), "{zero}");
        let far = p("party due 9999-12-31").server_refusal().unwrap();
        assert!(far.contains("due date"), "{far}");
        assert!(far.contains("year 9999"), "{far}");
        let start = p("party start 0001-06-01").server_refusal().unwrap();
        assert!(start.contains("start date"), "{start}");
        assert!(p("party start 9999-12-31 at 20:00")
            .server_refusal()
            .is_some());

        // Just inside, either way.
        assert_eq!(p("party due 0002-01-01").server_refusal(), None);
        assert_eq!(p("party due 9998-12-30").server_refusal(), None);
        assert_eq!(p("party start 9998-12-31").server_refusal(), None);
    }

    #[test]
    fn quoted_and_bracketed_values_carry_spaces() {
        let parsed = p(r#"Ship it *"needs review" +[Home Renovation] @'Ada Lovelace'"#);
        assert_eq!(parsed.labels, vec!["needs review"]);
        assert_eq!(parsed.project.as_deref(), Some("Home Renovation"));
        assert_eq!(parsed.assignees, vec!["Ada Lovelace"]);
        assert_eq!(parsed.title, "Ship it");
    }

    #[test]
    fn a_label_kept_in_the_title_stays_exactly_as_typed() {
        // An unknown `*label` that is left off the task must not take its words with it:
        // `**bold** _md_` was saved as `_md_` and `*needs review` as `review`.
        let clock = now();
        let kept = |input: &str, names: &[&str]| {
            let names: Vec<String> = names.iter().map(|n| (*n).to_string()).collect();
            parse_keeping(input, &clock, &names)
        };
        let parsed = kept("**bold** _md_", &["*bold**"]);
        assert_eq!(parsed.title, "**bold** _md_");
        assert!(parsed.labels.is_empty());
        assert!(
            !parsed.has_magic(),
            "it is not highlighted as a label either"
        );

        let parsed = kept("*needs review", &["needs"]);
        assert_eq!(parsed.title, "*needs review");

        // Only the names given stay; a known label still leaves, case folded the way
        // the label lookup folds it, so `*Waiting` stays when `waiting` was unknown.
        let parsed = kept("Call the VA *urgent *waiting *Waiting", &["waiting"]);
        assert_eq!(parsed.title, "Call the VA *waiting *Waiting");
        assert_eq!(parsed.labels, vec!["urgent"]);

        // A label named like a date is still not read as one.
        let parsed = kept("Plan *tomorrow", &["tomorrow"]);
        assert_eq!(parsed.title, "Plan *tomorrow");
        assert_eq!(parsed.due_date, None);

        // Only the label stays: a date it follows leaves the title as it would have if
        // the label had been known, so whether a label exists changes nothing else.
        let parsed = kept("pay rent due friday *bills", &["bills"]);
        assert_eq!(parsed.title, "pay rent *bills");
        assert_eq!(local(parsed.due_date), "2026-08-28 23:59");

        // Nothing kept is exactly `parse`.
        assert_eq!(kept("Fix *bug due friday", &[]), p("Fix *bug due friday"));
    }

    #[test]
    fn the_last_project_wins() {
        // Retyping a project should correct it rather than be silently ignored.
        let parsed = p("Task +Work +Home");
        assert_eq!(parsed.project.as_deref(), Some("Home"));
    }

    #[test]
    fn priority_must_be_one_to_five() {
        assert_eq!(p("Fix it !1").priority, Some(1));
        assert_eq!(p("Fix it !5").priority, Some(5));
        // Out of range, so it is punctuation and stays in the title.
        let parsed = p("Fix it !9");
        assert_eq!(parsed.priority, None);
        assert_eq!(parsed.title, "Fix it !9");
    }

    #[test]
    fn punctuation_that_is_not_a_token_stays_in_the_title() {
        // A magic token has to start a word, so arithmetic and email survive.
        let parsed = p("Email bob@example.com about 2*3 and the cost +tax");
        assert!(parsed.assignees.is_empty());
        assert!(parsed.labels.is_empty());
        assert_eq!(parsed.project.as_deref(), Some("tax"));
        assert_eq!(parsed.title, "Email bob@example.com about 2*3 and the cost");
    }

    #[test]
    fn an_exclamation_mark_is_still_punctuation() {
        let parsed = p("Ship it already!");
        assert_eq!(parsed.title, "Ship it already!");
        assert_eq!(parsed.priority, None);
    }

    #[test]
    fn a_label_named_like_a_date_is_not_read_as_one() {
        // Prefixed tokens are removed before date matching, so this stays a label.
        let parsed = p("Plan *tomorrow");
        assert_eq!(parsed.labels, vec!["tomorrow"]);
        assert_eq!(parsed.due_date, None);
        assert_eq!(parsed.title, "Plan");
    }

    #[test]
    fn a_date_at_the_end_comes_out_of_the_title() {
        // This read "Call Bob due tomorrow about the invoice" until BUG-29: mid-sentence,
        // the date now stays, which `a_date_mid_sentence_stays_in_the_title` asserts.
        let parsed = p("Call Bob about the invoice due tomorrow");
        assert_eq!(parsed.title, "Call Bob about the invoice");
        assert_eq!(local(parsed.due_date), "2026-08-27 23:59");
    }

    #[test]
    fn a_bare_date_phrase_sets_the_due_date() {
        let parsed = p("Standup tomorrow at 9am");
        assert_eq!(parsed.title, "Standup");
        assert_eq!(local(parsed.due_date), "2026-08-27 09:00");
    }

    #[test]
    fn start_and_due_are_separate_fields() {
        let parsed = p("Migrate the database start monday due friday");
        assert_eq!(parsed.title, "Migrate the database");
        assert_eq!(local(parsed.start_date), "2026-08-31 00:00");
        assert_eq!(local(parsed.due_date), "2026-08-28 23:59");
    }

    #[test]
    fn repeats_parse_with_and_without_a_count() {
        assert_eq!(
            p("Water plants every week").repeat,
            Some(Repeat {
                every: 1,
                unit: Unit::Week
            })
        );
        assert_eq!(
            p("Standup every 2 days").repeat,
            Some(Repeat {
                every: 2,
                unit: Unit::Day
            })
        );
        assert_eq!(p("Water plants every week").title, "Water plants");
        assert!(p("Rent every month").repeat.unwrap().is_monthly());
        assert_eq!(p("Standup every 2 days").repeat.unwrap().seconds(), 172_800);
    }

    #[test]
    fn every_without_a_unit_is_left_in_the_title() {
        let parsed = p("Check every server");
        assert_eq!(parsed.repeat, None);
        assert_eq!(parsed.title, "Check every server");
    }

    #[test]
    fn tokens_are_reported_in_input_order_for_highlighting() {
        let input = "Fix *bug +Work !2 due tomorrow";
        let parsed = parse(input, &now());
        let kinds: Vec<TokenKind> = parsed.tokens.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TokenKind::Label,
                TokenKind::Project,
                TokenKind::Priority,
                TokenKind::DueDate,
            ]
        );
        // Every reported span must actually be the text it claims.
        assert_eq!(&input[parsed.tokens[0].range.clone()], "*bug");
        assert_eq!(&input[parsed.tokens[3].range.clone()], "due tomorrow");
    }

    #[test]
    fn a_bare_prefix_character_is_not_a_token() {
        let parsed = p("Rate this * out of 5");
        assert!(parsed.labels.is_empty());
        assert_eq!(parsed.title, "Rate this * out of 5");
    }

    #[test]
    fn an_empty_input_produces_an_empty_task() {
        assert_eq!(p("").title, "");
        assert_eq!(p("   ").title, "");
    }

    #[test]
    fn a_title_of_only_magic_leaves_an_empty_title() {
        // The caller decides what to do about it; the parser does not invent a title.
        let parsed = p("*label +Project !1");
        assert_eq!(parsed.title, "");
        assert_eq!(parsed.labels, vec!["label"]);
    }

    #[test]
    fn an_ordinary_word_that_starts_like_a_month_is_not_a_date() {
        // A three-letter prefix match read `Dec`ide as December, so "Decide 3 things to
        // do" became a task called "things to do" due on 3 December -- a date the user
        // never typed, and two words gone from the title. The month reading is whole-word
        // now, so each of these is a title and nothing else.
        for input in [
            "Decide 3 things to do",
            "Run marathon 26",
            "Augment 4 diagrams",
            "Januar 5 revisions",
        ] {
            let parsed = p(input);
            assert_eq!(
                parsed.title, input,
                "{input:?} lost words to a date that is not there"
            );
            assert_eq!(local(parsed.due_date), "none", "{input:?}");
        }
    }

    #[test]
    fn a_month_and_a_day_still_read_as_a_date() {
        // The whole-word rule must not cost the spellings people actually use. `sept` is
        // the one four-letter form, and it is why `month_name` is a table rather than a
        // truncation.
        for (input, title, due) in [
            ("Taxes due apr 15", "Taxes", "2027-04-15 23:59"),
            ("Taxes due april 15", "Taxes", "2027-04-15 23:59"),
            ("Taxes due 15 apr", "Taxes", "2027-04-15 23:59"),
            ("Party due sept 9", "Party", "2026-09-09 23:59"),
            ("Party due september 9", "Party", "2026-09-09 23:59"),
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, title, "{input:?}");
            assert_eq!(local(parsed.due_date), due, "{input:?}");
        }
    }

    #[test]
    fn a_number_in_prose_is_not_a_date() {
        // BUG-24. Each of these used to lose the number from the title *and* gain a due
        // date, several of them a year or more out. Both halves are asserted, because a
        // fix that stopped setting the date while still eating the text would pass a test
        // that only checked one.
        for input in [
            "llvm 1.6 GB",
            "llvm 1.6 GB and rust 432 MB",
            "costs 2.5 hours",
            "costs 2.5 hours of work",
            "ratio was 16.9 percent",
            "add 1/2 cup sugar",
            "takes 3-5 days",
            "score 10-12",
            "room 4.12",
            "ratio 16.9",
            "upgrade to 2.6.10",
            "bump to 1.2.3",
            "budget is 3.50 for this",
            "pages 27.08.26",
            "pick 1 2 3",
            // A four-digit year first and dots between is a version number's shape.
            "release 2026.1.5",
            "release 2026.08.27",
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, input, "{input:?} lost text to a date");
            assert_eq!(
                local(parsed.due_date),
                "none",
                "{input:?} gained a due date"
            );
            assert_eq!(
                local(parsed.start_date),
                "none",
                "{input:?} gained a start date"
            );
            assert!(
                !parsed.has_magic(),
                "{input:?} would be highlighted as a date"
            );
        }
    }

    #[test]
    fn a_bare_numeric_date_after_a_keyword_still_parses() {
        for (input, due, start) in [
            ("Call mom due 27.8", "2026-08-27 23:59", "none"),
            ("Call mom due 27/08", "2026-08-27 23:59", "none"),
            ("Call mom due 27-8", "2026-08-27 23:59", "none"),
            ("Call mom due 1.2.30", "2030-02-01 23:59", "none"),
            ("Call mom due 27.08.26", "2026-08-27 23:59", "none"),
            ("Call mom start 27/08", "none", "2026-08-27 00:00"),
            ("Call mom starting 27.8", "none", "2026-08-27 00:00"),
            ("Call mom start:27.8", "none", "2026-08-27 00:00"),
            ("Call mom due 2026.1.5", "2026-01-05 23:59", "none"),
            ("Call mom due 2026.08.27", "2026-08-27 23:59", "none"),
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, "Call mom", "{input:?}");
            assert_eq!(local(parsed.due_date), due, "{input:?}");
            assert_eq!(local(parsed.start_date), start, "{input:?}");
        }
    }

    #[test]
    fn the_keyword_is_decisive_even_before_a_decimal() {
        // The rule is the keyword, not a guess at what follows it: `due 2.5 hours` is a
        // date, 2 May. Typing `due` is asking for one. Since BUG-29 `hours` following it
        // keeps the phrase in the title; at the end it comes out.
        let parsed = p("due 2.5 hours");
        assert_eq!(parsed.title, "due 2.5 hours");
        assert_eq!(local(parsed.due_date), "2027-05-02 23:59");
        let parsed = p("hours due 2.5");
        assert_eq!(parsed.title, "hours");
        assert_eq!(local(parsed.due_date), "2027-05-02 23:59");
    }

    #[test]
    fn an_unambiguous_date_needs_no_keyword() {
        // A four-digit year or a month name cannot be a decimal, a fraction or a version.
        for (input, due) in [
            ("Call mom 2026-08-27", "2026-08-27 23:59"),
            ("Call mom 27/08/2026", "2026-08-27 23:59"),
            ("Call mom 27.8.2026", "2026-08-27 23:59"),
            ("Call mom 27aug", "2026-08-27 23:59"),
            ("Call mom 27aug26", "2026-08-27 23:59"),
            ("Call mom aug 27", "2026-08-27 23:59"),
            ("Call mom 27 aug 2026", "2026-08-27 23:59"),
            ("Call mom august 27", "2026-08-27 23:59"),
            ("Call mom tomorrow", "2026-08-27 23:59"),
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, "Call mom", "{input:?}");
            assert_eq!(local(parsed.due_date), due, "{input:?}");
        }
    }

    #[test]
    fn a_due_field_reads_a_bare_numeric_date() {
        // The edit form's Due field and the `d` prompt hold nothing but a date, so the
        // keyword is implied there.
        for (input, due) in [
            ("27.8", "2026-08-27 23:59"),
            ("27/08", "2026-08-27 23:59"),
            ("1.2.30", "2030-02-01 23:59"),
            ("due 27.8", "2026-08-27 23:59"),
            ("tomorrow", "2026-08-27 23:59"),
            ("2026-08-27", "2026-08-27 23:59"),
        ] {
            assert_eq!(local(parse_due(input, &now())), due, "{input:?}");
        }
        assert_eq!(parse_due("not a date", &now()), None);
        assert_eq!(parse_due("start monday", &now()), None);
    }

    #[test]
    fn a_date_mid_sentence_stays_in_the_title() {
        // BUG-29, the user's own sentence. The date is still set; the title is what they
        // typed, full stop after the year and all.
        let input = "I can't wait to goto the Azores on March 10, 2027. Is that the date?";
        let parsed = p(input);
        assert_eq!(parsed.title, input);
        assert_eq!(local(parsed.due_date), "2027-03-10 23:59");
        assert_eq!(parsed.tokens.len(), 1);
        assert_eq!(parsed.tokens[0].kind, TokenKind::DueDate);
        assert_eq!(&input[parsed.tokens[0].range.clone()], "March 10, 2027.");

        for (input, due) in [
            ("tomorrow buy milk", "2026-08-27 23:59"),
            ("meet on aug 27 at the cafe", "2026-08-27 23:59"),
            (
                "Call Bob due tomorrow about the invoice",
                "2026-08-27 23:59",
            ),
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, input, "{input:?}");
            assert_eq!(local(parsed.due_date), due, "{input:?}");
            assert!(parsed.has_magic(), "{input:?} would not be highlighted");
        }
    }

    #[test]
    fn a_date_at_the_end_still_comes_out() {
        for (input, title) in [
            ("call mom tomorrow", "call mom"),
            // The full stop is part of the date's word, so it goes with it.
            ("call mom tomorrow.", "call mom"),
            ("call mom tomorrow  ", "call mom"),
            // Punctuation belonging to the text before the date is not the date's.
            ("Is it booked? tomorrow", "Is it booked?"),
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, title, "{input:?}");
            assert_eq!(local(parsed.due_date), "2026-08-27 23:59", "{input:?}");
        }

        // Tokens that are removed themselves do not count as something following it.
        let parsed = p("pay rent due friday *bills !3");
        assert_eq!(parsed.title, "pay rent");
        assert_eq!(local(parsed.due_date), "2026-08-28 23:59");
        assert_eq!(parsed.labels, vec!["bills"]);
        assert_eq!(parsed.priority, Some(3));

        let parsed = p("water plants tomorrow every week +Home");
        assert_eq!(parsed.title, "water plants");
        assert_eq!(local(parsed.due_date), "2026-08-27 23:59");

        // A quoted or bracketed project is one removed token, spaces and all.
        for input in [
            r#"pay rent due friday +"Home Improvement""#,
            "pay rent due friday +[Home Improvement]",
        ] {
            let parsed = p(input);
            assert_eq!(parsed.title, "pay rent", "{input:?}");
            assert_eq!(local(parsed.due_date), "2026-08-28 23:59", "{input:?}");
            assert_eq!(
                parsed.project.as_deref(),
                Some("Home Improvement"),
                "{input:?}"
            );
        }

        // A word that is not a token does count, even one that only looks like one, and
        // so does a non-ASCII letter or an emoji: those are text, not punctuation.
        for input in ["fix it tomorrow !9", "tomorrow café", "tomorrow 🎉"] {
            let parsed = p(input);
            assert_eq!(parsed.title, input, "{input:?}");
            assert_eq!(local(parsed.due_date), "2026-08-27 23:59", "{input:?}");
        }
    }

    #[test]
    fn two_dates_are_each_judged_by_what_follows_them() {
        // Both at the end: each is followed only by the other, which is itself removed.
        let parsed = p("Migrate the database start monday due friday.");
        assert_eq!(parsed.title, "Migrate the database");
        assert_eq!(local(parsed.start_date), "2026-08-31 00:00");
        assert_eq!(local(parsed.due_date), "2026-08-28 23:59");

        // One mid-sentence, one at the end: only the last comes out, both are set.
        let parsed = p("start monday on the report due friday");
        assert_eq!(parsed.title, "start monday on the report");
        assert_eq!(local(parsed.start_date), "2026-08-31 00:00");
        assert_eq!(local(parsed.due_date), "2026-08-28 23:59");
        assert_eq!(parsed.tokens.len(), 2);
    }

    #[test]
    fn unicode_survives_intact() {
        let parsed = p("Réserver le café *déjeuner +Vacances");
        assert_eq!(parsed.title, "Réserver le café");
        assert_eq!(parsed.labels, vec!["déjeuner"]);
        assert_eq!(parsed.project.as_deref(), Some("Vacances"));
    }

    #[test]
    fn due_text_is_iso_in_the_readers_zone() {
        // 2027-03-11T04:59Z is 10 March 23:59 at -05:00 (BUG-30).
        let due = "2027-03-11T04:59:00Z".parse::<jiff::Timestamp>().unwrap();
        assert_eq!(due_text(Some(due), &now()), "2027-03-10");
        let at_two = "2027-03-10T19:00:00Z".parse::<jiff::Timestamp>().unwrap();
        assert_eq!(due_text(Some(at_two), &now()), "2027-03-10 at 14:00");
        assert_eq!(due_text(None, &now()), "");
    }

    #[test]
    fn due_text_reads_back_to_the_same_instant() {
        for due in [
            "2027-03-11T04:59:00Z".parse::<jiff::Timestamp>().unwrap(),
            "2027-03-10T19:00:00Z".parse::<jiff::Timestamp>().unwrap(),
            "2026-12-01T05:30:00Z".parse::<jiff::Timestamp>().unwrap(),
        ] {
            let text = due_text(Some(due), &now());
            assert_eq!(parse_due(&text, &now()), Some(due), "{text:?}");
        }
    }

    #[test]
    fn a_start_field_begins_the_day_and_reads_back() {
        let start = parse_start("2027-03-10", &now()).unwrap();
        assert_eq!(start.to_string(), "2027-03-10T05:00:00Z");
        assert_eq!(start_text(Some(start), &now()), "2027-03-10");
        assert_eq!(parse_start("start 2027-03-10", &now()), Some(start));
        let at_two = parse_start("2027-03-10 at 14:00", &now());
        assert_eq!(start_text(at_two, &now()), "2027-03-10 at 14:00");
        assert_eq!(parse_start("soonish", &now()), None);
    }

    #[test]
    fn due_text_in_a_repeated_hour_reads_back_as_the_earlier_one() {
        // 2027-11-07 01:30 happens twice in New York: 05:30Z at EDT, then 06:30Z at EST.
        let now = jiff::civil::datetime(2027, 1, 15, 10, 0, 0, 0)
            .to_zoned_datetime(new_york())
            .unwrap();
        let first = "2027-11-07T05:30:00Z".parse::<jiff::Timestamp>().unwrap();
        let second = "2027-11-07T06:30:00Z".parse::<jiff::Timestamp>().unwrap();

        assert_eq!(due_text(Some(first), &now), "2027-11-07 at 01:30");
        assert_eq!(due_text(Some(second), &now), "2027-11-07 at 01:30");
        assert_eq!(parse_due("2027-11-07 at 01:30", &now), Some(first));
        // The documented exception: retyped, the second reading becomes the first.
        // Untouched, the form never parses it, so the stored instant stands.
        assert_ne!(parse_due(&due_text(Some(second), &now), &now), Some(second));
    }
}
