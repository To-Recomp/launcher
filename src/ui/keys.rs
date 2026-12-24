//! Launcher key names of the events a binding captures (see the backend's `keys.rs`). A binding
//! names a physical key by its US legend; GPUI only reports what the layout prints, so the common
//! layouts that move letters or digits are mapped back.

/// What an AZERTY digit key prints unshifted, in the order of the keys 1 to 0.
const FRENCH_DIGITS: [&str; 10] = ["&", "é", "\"", "'", "(", "-", "è", "_", "ç", "à"];
const BELGIAN_DIGITS: [&str; 10] = ["&", "é", "\"", "'", "(", "§", "è", "!", "ç", "à"];

/// `key` as the US layout names the physical key, for a keyboard set to `layout`.
fn physical<'a>(key: &'a str, layout: &str) -> &'a str {
    let layout = layout.to_ascii_lowercase();
    // Canadian French is QWERTY and Swiss French is QWERTZ.
    let swiss = layout.contains("swiss") || layout.contains("switzerland");
    let belgian = layout.contains("belgi");
    let azerty = belgian || (layout.contains("french") && !swiss && !layout.contains("canad"));
    let qwertz = swiss || layout.contains("german") || layout.contains("austria");
    if azerty {
        let digits = if belgian {
            BELGIAN_DIGITS
        } else {
            FRENCH_DIGITS
        };
        if let Some(i) = digits.iter().position(|d| *d == key) {
            return ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"][i];
        }
        match key {
            "a" => "q",
            "q" => "a",
            "z" => "w",
            "w" => "z",
            other => other,
        }
    } else if qwertz {
        match key {
            "y" => "z",
            "z" => "y",
            other => other,
        }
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
    }
}
