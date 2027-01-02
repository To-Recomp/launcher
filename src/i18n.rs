//! The interface's messages. English is the source (`assets/i18n/en.json`); other languages
//! translate what they can. `{name}` placeholders take their value from the caller.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::LazyLock;

/// The languages the launcher ships. Adding one is adding its catalog here; the first is the
/// fallback.
const CATALOGS: [(&str, &str); 2] = [
    ("en", include_str!("../assets/i18n/en.json")),
    ("fr", include_str!("../assets/i18n/fr.json")),
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);

type Messages = HashMap<String, String>;

static PARSED: LazyLock<[Messages; CATALOGS.len()]> = LazyLock::new(|| {
    CATALOGS.map(|(_, json)| serde_json::from_str(json).expect("a valid message catalog"))
});

/// The language of the interface.
pub fn locale() -> &'static str {
    CATALOGS[CURRENT.load(Ordering::Relaxed)].0
}

/// The shipped language that best matches the system's preferences (`en-GB` -> `en`), else English.
pub fn detect<'a>(preferred: impl IntoIterator<Item = &'a str>) -> &'static str {
    for wanted in preferred {
        let language = wanted.split(['-', '_', '.']).next().unwrap_or(wanted);
        if let Some((code, _)) = CATALOGS
            .iter()
            .find(|(code, _)| code.eq_ignore_ascii_case(language))
        {
            return code;
        }
    }
    CATALOGS[0].0
}

/// The one chosen in the launcher settings, else the closest to the system's, else English.
pub fn start(chosen: Option<&str>) {
    let code = match chosen {
        Some(chosen) => detect([chosen]),
        None => {
            let system: Vec<String> = sys_locale::get_locales().collect();
            detect(system.iter().map(String::as_str))
        }
    };
    let index = CATALOGS.iter().position(|(c, _)| *c == code).unwrap_or(0);
    CURRENT.store(index, Ordering::Relaxed);
}

/// The message for `key`, when there is one (for keys built from data, like a setting's id).
pub fn lookup(key: &str) -> Option<&'static str> {
    let all: &'static [Messages; CATALOGS.len()] = &PARSED;
    all[CURRENT.load(Ordering::Relaxed)]
        .get(key)
        .or_else(|| all[0].get(key))
        .map(String::as_str)
}

/// The message for `key` in the current language, else in English, else the key.
pub fn t(key: &'static str) -> &'static str {
    lookup(key).unwrap_or(key)
}

/// `t` with `{name}` placeholders replaced.
pub fn tf(key: &'static str, params: &[(&str, &str)]) -> String {
    fill(t(key), params)
}

fn fill(text: &str, params: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        let replaced = after.find('}').and_then(|close| {
            let name = &after[..close];
            params
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, value)| (*value, close))
        });
        match replaced {
            Some((value, close)) => {
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_closest_shipped_language_is_chosen() {
        assert_eq!(detect(["fr-BE"]), "fr");
        assert_eq!(detect(["de-DE", "fr_FR.UTF-8"]), "fr");
        assert_eq!(detect(["EN-gb"]), "en");
        assert_eq!(detect(["ja-JP"]), "en");
        assert_eq!(detect([]), "en");
    }

    #[test]
    fn every_french_message_has_an_english_source_and_the_same_placeholders() {
        let [en, fr] = &*PARSED;
        let placeholders = |text: &str| {
            let mut names: Vec<String> = text
                .split('{')
                .skip(1)
                .filter_map(|part| part.split_once('}').map(|(name, _)| name.to_string()))
                .collect();
            names.sort();
            names
        };
        for (key, text) in fr {
            let source = en
                .get(key)
                .unwrap_or_else(|| panic!("{key} has no English"));
            assert_eq!(placeholders(text), placeholders(source), "{key}");
        }
    }

    #[test]
    fn placeholders_take_their_values_and_unknown_ones_stay() {
        assert_eq!(
            fill("{game} {tag} {nope} {", &[("game", "Abyss"), ("tag", "v1")]),
            "Abyss v1 {nope} {"
        );
    }
}
