//! Launcher key names of the events a binding captures (see the backend's `keys.rs`). A binding
//! names a physical key by its US legend; GPUI only reports what the layout prints, so the common
//! layouts that move letters or digits are mapped back.

/// What the digit keys print unshifted on layouts where that is not the digit, in the order of the
/// keys 1 to 0.
const FRENCH_DIGITS: [&str; 10] = ["&", "é", "\"", "'", "(", "-", "è", "_", "ç", "à"];
const BELGIAN_DIGITS: [&str; 10] = ["&", "é", "\"", "'", "(", "§", "è", "!", "ç", "à"];
const CZECH_DIGITS: [&str; 10] = ["+", "ě", "š", "č", "ř", "ž", "ý", "á", "í", "é"];
const SLOVAK_DIGITS: [&str; 10] = ["+", "ľ", "š", "č", "ť", "ž", "ý", "á", "í", "é"];

/// The letter keys of the US layout, row by row, and what other layouts print on the same keys.
const US: &str = "qwertyuiopasdfghjkl;zxcvbnm,./";
const AZERTY: &str = "azertyuiopqsdfghjklmwxcvbn,;:!";
const DVORAK: &str = "',.pyfgcrlaoeuidhtns;qjkxbmwvz";
const COLEMAK: &str = "qwfpgjluy;arstdhneiozxcvbkm,./";

/// Linux names a key that prints a non-ASCII character after its keysym; Windows sends the
/// character itself.
fn character(key: &str) -> &str {
    match key {
        "eacute" => "é",
        "egrave" => "è",
        "ccedilla" => "ç",
        "agrave" => "à",
        "section" => "§",
        "ecaron" => "ě",
        "scaron" => "š",
        "ccaron" => "č",
        "rcaron" => "ř",
        "zcaron" => "ž",
        "yacute" => "ý",
        "aacute" => "á",
        "iacute" => "í",
        "lcaron" => "ľ",
        "tcaron" => "ť",
        other => other,
    }
}

/// The US legend of the key that prints `key` on a layout printing `printed`.
fn moved<'a>(key: &'a str, printed: &str) -> &'a str {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => printed.find(c).map_or(key, |i| &US[i..i + 1]),
        _ => key,
    }
}

/// `key` as the US layout names the physical key, for a keyboard set to `layout`.
fn physical<'a>(key: &'a str, layout: &str) -> &'a str {
    let layout = layout.to_lowercase();
    let has = |part: &str| layout.contains(part);
    // Canadian French is QWERTY and Swiss French is QWERTZ.
    let swiss = has("swiss") || has("switzerland");
    let belgian = has("belgi");
    let dvorak = has("dvorak");
    let digits = if belgian {
        Some(&BELGIAN_DIGITS)
    } else if has("french") && !swiss && !has("canad") && !has("bepo") && !dvorak {
        Some(&FRENCH_DIGITS)
    } else if has("czech") {
        Some(&CZECH_DIGITS)
    } else if has("slovak") {
        Some(&SLOVAK_DIGITS)
    } else {
        None
    };
    if let Some(digits) = digits {
        let printed = character(key);
        if let Some(i) = digits.iter().position(|d| *d == printed) {
            return ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"][i];
        }
    }
    let qwertz = !has("qwerty")
        && !dvorak
        && !has("neo")
        && (swiss
            || [
                "german", "austria", "czech", "slovak", "hungar", "sloven", "croat", "albanian",
                "qwertz",
            ]
            .iter()
            .any(|name| has(name)));
    if belgian || digits == Some(&FRENCH_DIGITS) {
        moved(key, AZERTY)
    } else if qwertz {
        match key {
            "y" => "z",
            "z" => "y",
            other => other,
        }
    } else if dvorak && (has("english") || has("united states")) && !has("handed") {
        moved(key, DVORAK)
    } else if has("colemak") && !has("dh") {
        moved(key, COLEMAK)
    } else {
        key
    }
}

/// The binding name of a key press (`Keystroke::key`); `None` for keys a binding can't hold.
pub fn key_name(key: &str, layout: &str) -> Option<String> {
    let key = physical(key, layout);
    let named = match key {
        "space" => "Space",
        "enter" => "Return",
        "escape" => "Escape",
        "tab" => "Tab",
        "backspace" => "Backspace",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "insert" => "Insert",
        "delete" => "Delete",
        "home" => "Home",
        "end" => "End",
        "pageup" => "Page Up",
        "pagedown" => "Page Down",
        _ => {
            let mut chars = key.chars();
            return match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => {
                    Some(c.to_ascii_uppercase().to_string())
                }
                (Some('f'), Some(_)) => key[1..]
                    .parse::<u8>()
                    .ok()
                    .filter(|n| (1..=12).contains(n))
                    .map(|n| format!("F{n}")),
                _ => None,
            };
        }
    };
    Some(named.to_string())
}

#[cfg(test)]
mod tests {
    use super::key_name;

    #[test]
    fn keys_take_the_backend_s_names() {
        let us = |key| key_name(key, "English (US)");
        assert_eq!(us("a").as_deref(), Some("A"));
        assert_eq!(us("7").as_deref(), Some("7"));
        assert_eq!(us("enter").as_deref(), Some("Return"));
        assert_eq!(us("pagedown").as_deref(), Some("Page Down"));
        assert_eq!(us("f12").as_deref(), Some("F12"));
        assert_eq!(us("f13"), None);
        assert_eq!(us(";"), None);
    }

    #[test]
    fn a_binding_names_the_physical_key_on_layouts_that_move_it() {
        let name = |key, layout| key_name(key, layout).unwrap();
        assert_eq!(name("a", "French"), "Q");
        assert_eq!(name("z", "French"), "W");
        assert_eq!(name("é", "French"), "2");
        assert_eq!(name("a", "Belgian"), "Q");
        assert_eq!(name("y", "German"), "Z");
        assert_eq!(name("a", "French (Canada)"), "A");
        assert_eq!(name("y", "Swiss French"), "Z");
        // Linux reports non-ASCII keys by their keysym names.
        assert_eq!(name("eacute", "French"), "2");
        assert_eq!(name("section", "Belgian"), "6");
        assert_eq!(name("ecaron", "Czech"), "2");
        assert_eq!(name("y", "Czech"), "Z");
        assert_eq!(name("y", "Czech (QWERTY)"), "Y");
        // AZERTY prints "," on the M key and "m" on the semicolon key.
        assert_eq!(name(",", "French"), "M");
        assert_eq!(key_name("m", "French"), None);
        assert_eq!(name("p", "English (Dvorak)"), "R");
        assert_eq!(name("f", "English (Colemak)"), "E");
    }
}
