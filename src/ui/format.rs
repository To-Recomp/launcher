//! Numbers, sizes, dates and release notes as the screens show them.

use chrono::{DateTime, Datelike, Local, Timelike, Utc};

use crate::i18n::locale;

/// Printf-style number formats of a slider (`%g` by default, `%d`, `%.Nf`).
pub fn slider_value(format: Option<&str>, value: f64) -> String {
    match format {
        Some("%d") => format!("{}", value.round() as i64),
        Some(f) => match f
            .strip_prefix("%.")
            .and_then(|rest| rest.strip_suffix('f'))
            .and_then(|digits| digits.parse::<usize>().ok())
        {
            Some(digits) => format!("{value:.digits$}"),
            None => value.to_string(),
        },
        None => value.to_string(),
    }
}

/// "812 B", "3.4 KB", "1.2 MB", with the interface language's decimal mark.
pub fn size(bytes: u64) -> String {
    let number = |value: f64| {
        let text = format!("{value:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        if locale() == "fr" {
            text.replace('.', ",")
        } else {
            text.to_string()
        }
    };
    let bytes = bytes as f64;
    if bytes < 1024.0 {
        format!("{} B", number(bytes))
    } else if bytes < 1024.0 * 1024.0 {
        format!("{} KB", number(bytes / 1024.0))
    } else {
        format!("{} MB", number(bytes / (1024.0 * 1024.0)))
    }
}

/// "0.9 s", "36 s", "2 min 5 s".
pub fn duration(seconds: f64) -> String {
    if seconds < 10.0 {
        format!("{seconds:.1} s")
    } else if seconds < 60.0 {
        format!("{} s", seconds.round())
    } else {
        format!(
            "{} min {} s",
            (seconds / 60.0).floor(),
            (seconds % 60.0).round()
        )
    }
}

const EN_MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const FR_MONTHS: [&str; 12] = [
    "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
    "déc.",
];

/// "Nov 21, 2026" ("21 nov. 2026"), or "" when the release has no date.
pub fn release_date(iso: Option<&str>) -> String {
    let Some(date) = iso.and_then(|iso| DateTime::parse_from_rfc3339(iso).ok()) else {
        return String::new();
    };
    let date = date.with_timezone(&Utc);
    let month = date.month0() as usize;
    if locale() == "fr" {
        format!("{} {} {}", date.day(), FR_MONTHS[month], date.year())
    } else {
        format!("{} {}, {}", EN_MONTHS[month], date.day(), date.year())
    }
}

/// The local date and time of a file, from its seconds since the Unix epoch.
pub fn file_time(seconds: u64) -> String {
    let Some(utc) = DateTime::from_timestamp(seconds as i64, 0) else {
        return String::new();
    };
    let at = utc.with_timezone(&Local);
    if locale() == "fr" {
        at.format("%d/%m/%Y %H:%M:%S").to_string()
    } else {
        at.format("%-m/%-d/%Y, %-I:%M:%S %p").to_string()
    }
}

/// The clock time of a catalog refresh.
pub fn clock(at: DateTime<Local>) -> String {
    if locale() == "fr" {
        at.format("%H:%M").to_string()
    } else {
        let (pm, hour) = at.hour12();
        format!(
            "{hour:02}:{:02} {}",
            at.minute(),
            if pm { "PM" } else { "AM" }
        )
    }
}

/// `text` without the first `[label](target)` and `![alt](source)` markup: a link keeps its label,
/// an image goes.
fn without_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let image = rest[..open].ends_with('!');
        let parsed = rest[open + 1..].find(']').and_then(|close| {
            let after = &rest[open + 1 + close + 1..];
            let target = after.strip_prefix('(')?;
            let end = target.find(')')?;
            Some((&rest[open + 1..open + 1 + close], &target[end + 1..]))
        });
        match parsed {
            Some((label, after)) => {
                if image {
                    out.push_str(&rest[..open - 1]);
                    out.push(' ');
                } else {
                    out.push_str(&rest[..open]);
                    out.push_str(label);
                }
                rest = after;
            }
            None => {
                out.push_str(&rest[..open + 1]);
                rest = &rest[open + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// One markdown line as plain text, without what GitHub generates around an entry.
fn entry(line: &str) -> String {
    let mut line = line.trim_start();
    // A list or quote marker: `- `, `* `, `+ `, `> ` or `1. `.
    let digits = line.len() - line.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let marker = if digits > 0 && line[digits..].starts_with('.') {
        Some(digits + 1)
    } else {
        line.starts_with(['-', '*', '+', '>']).then_some(1)
    };
    if let Some(end) = marker {
        if line[end..].starts_with(char::is_whitespace) {
            line = line[end..].trim_start();
        }
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut kept = Vec::with_capacity(words.len());
    let mut i = 0;
    while i < words.len() {
        // "by @user in https://…/pull/1"
        if words[i] == "by"
            && words.get(i + 1).is_some_and(|w| w.starts_with('@'))
            && words.get(i + 2) == Some(&"in")
            && words.get(i + 3).is_some_and(|w| w.starts_with("http"))
        {
            i += 4;
            continue;
        }
        if !words[i].starts_with("http://") && !words[i].starts_with("https://") {
            kept.push(words[i]);
        }
        i += 1;
    }
    kept.join(" ")
        .replace(['*', '_', '`', '~'], "")
        .trim()
        .to_string()
}

/// The first `max` entries of a release's notes, one per markdown list item or line, and how many
/// more there are. Headings, code blocks, links, URLs and what GitHub generates around the entries
/// are left out.
pub fn release_entries(body: &str, max: usize) -> (Vec<String>, usize) {
    // Text between fences is code.
    let prose: String = body.split("```").step_by(2).collect::<Vec<_>>().join("\n");
    let mut all: Vec<String> = without_links(&prose)
        .lines()
        .filter(|line| {
            let heading = line.trim_start().trim_start_matches('#');
            !(line.trim_start().starts_with('#') && heading.starts_with(char::is_whitespace))
        })
        .map(entry)
        .filter(|line| !line.is_empty() && !line.to_ascii_lowercase().starts_with("full changelog"))
        .collect();
    let more = all.len().saturating_sub(max);
    all.truncate(max);
    (all, more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_formats() {
        assert_eq!(slider_value(Some("%d"), 2.6), "3");
        assert_eq!(slider_value(Some("%.2f"), 0.5), "0.50");
        assert_eq!(slider_value(None, 3.0), "3");
        assert_eq!(slider_value(Some("%g"), 0.25), "0.25");
    }

    #[test]
    fn durations_grow_their_unit() {
        assert_eq!(duration(0.94), "0.9 s");
        assert_eq!(duration(36.2), "36 s");
        assert_eq!(duration(125.0), "2 min 5 s");
    }

    #[test]
    fn release_notes_keep_the_entries_and_drop_what_github_adds() {
        let body = "## What's Changed\n\
            * fix: **crash** on `load` by @someone in https://github.com/a/b/pull/1\n\
            - see [the guide](https://example.test/x) ![shot](https://example.test/s.png)\n\
            ```\ncode\n```\n\
            1. third\n\
            **Full Changelog**: https://github.com/a/b/compare/v1...v2\n";
        assert_eq!(
            release_entries(body, 2),
            (
                vec![
                    "fix: crash on load".to_string(),
                    "see the guide".to_string()
                ],
                1
            )
        );
        assert_eq!(release_entries("", 2), (Vec::new(), 0));
    }

    #[test]
    fn an_undated_release_has_no_date() {
        assert_eq!(release_date(None), "");
        assert_eq!(release_date(Some("not a date")), "");
        assert_eq!(release_date(Some("2026-11-21T23:30:00Z")), "Nov 21, 2026");
    }
}
