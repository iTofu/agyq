use std::env;
use std::fmt::Write as _;
use std::io::{self, IsTerminal, Write};
use std::mem::MaybeUninit;

use anyhow::Result;
use chrono::{Local, TimeZone};

use crate::store::{now, read_json, Account, Bucket, Snapshot, Store};

const PACE: &str = "  (ahead of pace)";
const WEEK: f64 = 604800.0;
const LABELS: [(&str, &str); 4] = [
    ("gemini-5h", "Gemini 5h"),
    ("gemini-weekly", "Gemini 7d"),
    ("3p-5h", "Claude/GPT 5h"),
    ("3p-weekly", "Claude/GPT 7d"),
];

fn window() -> Option<libc::winsize> {
    let mut size = MaybeUninit::<libc::winsize>::zeroed();
    // SAFETY: ioctl writes a winsize into the supplied storage on success.
    if unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, size.as_mut_ptr()) } != 0 {
        return None;
    }
    Some(unsafe { size.assume_init() }).filter(|size| size.ws_col > 0)
}

fn columns() -> usize {
    env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&v| v > 0)
        .or_else(|| window().map(|size| size.ws_col as usize))
        .unwrap_or(100)
}

pub fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.next_if_eq(&'[').is_some() {
            chars.find(|v| ('@'..='~').contains(v));
        } else {
            plain.push(c);
        }
    }
    plain
}

// Terminal rows taken by the text, or None if it cannot be redrawn in place.
fn redrawable(text: &str) -> Option<usize> {
    let term = env::var("TERM").unwrap_or_default();
    if !io::stdout().is_terminal() || matches!(term.as_str(), "" | "dumb") {
        return None;
    }
    let size = window()?;
    let rows = plain(text)
        .lines()
        .map(|line| line.chars().count().max(1).div_ceil(size.ws_col as usize))
        .sum();
    (rows < size.ws_row as usize).then_some(rows)
}

fn show(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    stdout.write_all(text.as_bytes())?;
    stdout.flush()
}

enum Color {
    Plain,
    Basic,
    Indexed,
    True,
}

#[derive(Clone, Copy)]
enum Style {
    Bold,
    Tier,
    Active,
    Accent,
    Muted,
    Track,
    Ok,
    Warn,
    Critical,
}

impl Color {
    fn detect() -> Self {
        let term = env::var("TERM").unwrap_or_default();
        let mode = env::var("COLORTERM")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !io::stdout().is_terminal() || env::var_os("NO_COLOR").is_some() || term == "dumb" {
            Self::Plain
        } else if matches!(mode.as_str(), "truecolor" | "24bit") {
            Self::True
        } else if term.contains("256color") {
            Self::Indexed
        } else {
            Self::Basic
        }
    }

    fn paint(&self, style: Style, text: &str) -> String {
        let (rgb, indexed, basic) = match style {
            Style::Bold => ("1", "1", "1"),
            Style::Tier => ("1;38;2;122;162;247", "1;38;5;111", "1;94"),
            Style::Active => ("1;30;48;2;122;162;247", "1;30;48;5;111", "1;30;104"),
            Style::Accent => ("38;2;122;162;247", "38;5;111", "94"),
            Style::Muted => ("38;2;126;134;173", "38;5;103", "90"),
            Style::Track => ("38;2;57;63;84", "38;5;238", "90"),
            Style::Ok => ("38;2;139;182;106", "38;5;107", "32"),
            Style::Warn => ("38;2;198;193;107", "38;5;143", "93"),
            Style::Critical => ("38;2;221;105;127", "38;5;168", "31"),
        };
        let code = match self {
            Self::Plain => return text.to_owned(),
            Self::True => rgb,
            Self::Indexed => indexed,
            Self::Basic => basic,
        };
        format!("\x1b[{code}m{text}\x1b[0m")
    }
}

fn duration(seconds: i64) -> String {
    let minutes = ((seconds + 59) / 60).max(1);
    let hours = minutes / 60;
    if hours >= 24 {
        return format!("{}d {}h", hours / 24, hours % 24);
    }
    if hours > 0 {
        return format!("{hours}h {:02}m", minutes % 60);
    }
    format!("{minutes}m")
}

fn clock(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.format("%b %e %H:%M").to_string())
        .unwrap_or_else(|| "?".into())
}

fn ahead(key: &str, bucket: &Bucket, observed: f64, time: f64) -> bool {
    let (Some(left), Some(reset)) = (bucket.percent(), bucket.1) else {
        return false;
    };
    let elapsed = WEEK - (reset as f64 - observed);
    matches!(key, "gemini-weekly" | "3p-weekly")
        && observed <= time
        && time < reset as f64
        && elapsed >= 86400.0
        && 100.0 - left - 100.0 * elapsed / WEEK >= 15.0
}

struct Display {
    color: Color,
    columns: usize,
    width: usize,
    remaining: bool,
    time: f64,
}

impl Display {
    fn meter(&self, left: f64) -> String {
        let used = ((100.0 - left) * 10.0).round() as usize;
        let style = match used {
            900.. => Style::Critical,
            700.. => Style::Warn,
            _ => Style::Ok,
        };
        let tenths = if self.remaining { 1000 - used } else { used };
        let pct = format!("{}%", tenths as f64 / 10.0);
        let value = self.color.paint(style, &format!("{pct:>6}"));
        if self.width == 0 {
            return value;
        }
        let halves = tenths * self.width / 500;
        let mut fill = "━".repeat(halves / 2);
        if halves % 2 != 0 {
            fill.push('╸');
        }
        let track = "─".repeat(self.width - halves.div_ceil(2));
        format!(
            "{}{} {value}",
            self.color.paint(style, &fill),
            self.color.paint(Style::Track, &track)
        )
    }

    fn quota(&self, name: &str, bucket: &Bucket, pace: bool) -> String {
        let color = &self.color;
        let pad = if self.width > 0 { self.width + 1 } else { 0 };
        let window = LABELS.iter().find(|(key, _)| *key == name);
        let label = window.map_or(name, |(_, label)| *label);
        let mut text = color.paint(Style::Muted, &format!("{:<14}", format!("{label}:")));
        text.push(' ');
        let reset = bucket.1.filter(|&ts| ts > 0);
        let expired = reset.is_some_and(|ts| ts as f64 <= self.time);
        let percent = bucket.percent();
        // Assume a fresh local window until AGY reports its next usage and reset.
        if expired && window.is_some() && percent.is_some() {
            text.push_str(&self.meter(100.0));
            return text;
        }
        if expired {
            text.push_str(&" ".repeat(pad));
            text.push_str(&color.paint(Style::Warn, "     ?"));
        } else if let Some(left) = percent {
            text.push_str(&self.meter(left));
        } else {
            text.push_str(&" ".repeat(pad));
            text.push_str(&bucket.0);
            text.push_str(" left");
        }
        let Some(reset) = reset else { return text };
        let mut wrap = self.columns < 47 || percent.is_none();
        let mut when;
        if expired {
            when = if self.columns >= 50 {
                format!("reset  {}", clock(reset))
            } else {
                "reset passed".into()
            };
        } else {
            let countdown = format!("in {}", duration(reset - self.time.floor() as i64));
            when = if self.columns >= 63 {
                format!("resets {}  {countdown}", clock(reset))
            } else {
                countdown.clone()
            };
            if pace {
                let space = self.columns.saturating_sub(30 + pad + PACE.len());
                if when.len() > space {
                    when = countdown;
                }
                wrap |= when.len() > space;
            }
        }
        text.push_str(if wrap { "\n       " } else { "  " });
        text.push_str(&color.paint(Style::Muted, &when));
        if pace {
            text.push_str(&color.paint(Style::Accent, PACE));
        }
        text
    }

    fn account(&self, index: usize, account: &Account, active: bool, row: &Row, out: &mut String) {
        let c = &self.color;
        out.push_str(&c.paint(Style::Muted, &format!("{index:>3}  ")));
        out.push_str(&c.paint(Style::Bold, &account.email));
        if active {
            out.push_str("  ");
            if matches!(c, Color::Plain) {
                out.push_str("[ACTIVE]");
            } else {
                out.push_str(&c.paint(Style::Active, " ACTIVE "));
            }
        }
        let record = match row {
            Ok(s) => s,
            Err(message) => {
                writeln!(
                    out,
                    "\n{}",
                    c.paint(Style::Muted, &format!("     └ {message}"))
                )
                .unwrap();
                return;
            }
        };
        let mut space = self
            .columns
            .saturating_sub(account.email.chars().count() + 5 + if active { 10 } else { 0 });
        let tier = &record.plan_tier;
        if !tier.is_empty() {
            let size = tier.chars().count();
            if space < size + 4 {
                out.push_str("\n     ");
                space = self.columns.saturating_sub(5 + size);
            } else {
                out.push_str(&c.paint(Style::Muted, "  · "));
                space -= 4 + size;
            }
            out.push_str(&c.paint(Style::Tier, tier));
        }
        let minutes = ((self.time - record.observed) / 60.0) as i64;
        let age = if minutes < 1 {
            "just now".into()
        } else {
            format!("{} ago", duration(minutes * 60))
        };
        let updated = if space >= 40 {
            format!("updated {}  ·  {age}", clock(record.observed as i64))
        } else {
            age
        };
        out.push_str(if space >= 16 { "   " } else { "\n     " });
        writeln!(out, "{}", c.paint(Style::Muted, &updated)).unwrap();

        let mut rows: Vec<_> = record.buckets.iter().collect();
        rows.sort_by_key(|(key, _)| {
            LABELS
                .iter()
                .position(|(k, _)| k == key)
                .unwrap_or(LABELS.len())
        });
        for (idx, (name, bucket)) in rows.iter().enumerate() {
            let branch = if idx + 1 == rows.len() { "└" } else { "├" };
            let line = self.quota(
                name,
                bucket,
                ahead(name, bucket, record.observed, self.time),
            );
            writeln!(out, "     {} {line}", c.paint(Style::Muted, branch)).unwrap();
        }
    }

    fn accounts(&self, accounts: &[Account], rows: &[Row], active: Option<&str>) -> String {
        let title = if self.remaining {
            "Accounts (remaining):"
        } else {
            "Accounts:"
        };
        let mut out = self.color.paint(Style::Bold, title);
        out.push('\n');
        for (i, (account, row)) in accounts.iter().zip(rows).enumerate() {
            if i > 0 {
                out.push('\n');
            }
            let active = active == Some(&account.key());
            self.account(i + 1, account, active, row, &mut out);
        }
        out
    }
}

type Row = std::result::Result<Snapshot, &'static str>;

fn read_row(store: &Store, account: &Account) -> Row {
    match read_json::<Snapshot>(&store.snapshot_path(&account.email)) {
        Ok(Some(s)) if s.valid(&account.email) => Ok(s),
        Ok(None) => Err("Waiting for an AGY status line update"),
        _ => Err("Could not read local quota data"),
    }
}

pub fn list(store: &Store, offline: bool, remaining: bool) -> Result<()> {
    let guard = store.lock(false)?;
    let accounts = store.accounts()?;
    if accounts.is_empty() {
        return Ok(show("No accounts. Run agyq add or agyq add EMAIL.\n")?);
    }
    let rows: Vec<_> = accounts.iter().map(|a| read_row(store, a)).collect();
    drop(guard);
    let columns = columns();
    let time = now();
    let has_pace = rows
        .iter()
        .flatten()
        .any(|s| s.buckets.iter().any(|(k, b)| ahead(k, b, s.observed, time)));
    let mut room = columns.saturating_sub(63);
    if has_pace && room >= 10 + PACE.len() {
        room -= PACE.len();
    }
    let width = if room >= 10 { room.min(30) } else { 0 };
    let display = Display {
        color: Color::detect(),
        columns,
        width,
        remaining,
        time,
    };
    let render = |active: Option<&str>| display.accounts(&accounts, &rows, active);
    let cached = store.cached_active();
    if offline || cached.is_some() {
        return Ok(show(&render(cached.flatten().as_deref()))?);
    }
    // Asking AGY takes seconds while the quota is already here. Show it now and
    // add the ACTIVE mark once AGY answers.
    let draft = render(None);
    let shown = redrawable(&draft).is_some();
    if shown {
        show(&draft)?;
    }
    let active = store.check_active(&accounts);
    if shown && active.is_none() {
        return Ok(());
    }
    let mut output = render(active.as_deref());
    // Measure again in case the window was resized while waiting.
    if let Some(rows) = redrawable(&draft).filter(|_| shown) {
        // Erase row by row. Some terminals save the screen to the scrollback on
        // ESC[J from the top row, which would leave a second copy of the list.
        let erase = "\x1b[2K\n".repeat(rows);
        output.insert_str(0, &format!("\x1b[{rows}A{erase}\x1b[{rows}A"));
    }
    Ok(show(&output)?)
}
