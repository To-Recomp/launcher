//! What is built into the program: icons (Lucide, ISC), fonts (Inter and JetBrains Mono, OFL)
//! and the games' logos.

use std::borrow::Cow;

use gpui_kit::{App, AssetSource, SharedString};

/// The interface's font, and the one of logs and file contents.
pub const SANS: &str = "Inter";
pub const MONO: &str = "JetBrains Mono";

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        fn icon(path: &str) -> Option<&'static [u8]> {
            match path {
                $(concat!("lucide/", $name, ".svg") =>
                    Some(include_bytes!(concat!("../../assets/lucide/", $name, ".svg"))),)*
                _ => None,
            }
        }
    };
}

icons!(
    "check",
    "chevron-down",
    "chevron-right",
    "download",
    "folder",
    "gamepad-2",
    "info",
    "minus",
    "monitor",
    "play",
    "save",
    "settings",
    "sliders-horizontal",
    "spinner",
    "square",
    "trash",
    "triangle-exclamation-point",
    "volume-2",
    "wand-sparkles",
    "x",
);

/// Our icons, then the ones the component library draws.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match icon(path) {
            Some(bytes) => Ok(Some(Cow::Borrowed(bytes))),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

pub fn add_fonts(cx: &mut App) -> gpui_kit::Result<()> {
    cx.text_system().add_fonts(
        [
            &include_bytes!("../../assets/fonts/Inter-Regular.ttf")[..],
            include_bytes!("../../assets/fonts/Inter-Italic.ttf"),
            include_bytes!("../../assets/fonts/Inter-Medium.ttf"),
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf"),
            include_bytes!("../../assets/fonts/Inter-Bold.ttf"),
            include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf"),
        ]
        .map(Cow::Borrowed)
        .into(),
    )
}

macro_rules! logos {
    ($($key:literal => $file:literal),* $(,)?) => {
        /// The logo of a game, by its name without "Tales of (the)" and spaces, lowercased.
        pub fn logo(key: &str) -> Option<&'static [u8]> {
            match key {
                $($key => Some(include_bytes!(concat!("../../assets/logos/", $file))),)*
                _ => None,
            }
        }
    };
}

logos!(
    "abyss" => "Abyss.png",
    "arise" => "Arise.png",
    "berseria" => "Berseria.png",
    "destiny" => "Destiny.png",
    "destiny2" => "Destiny2.png",
    "eternia" => "Eternia.png",
    "graces" => "Graces.png",
    "hearts" => "Hearts.png",
    "innocence" => "Innocence.png",
    "legendia" => "Legendia.png",
    "phantasia" => "Phantasia.png",
    "rebirth" => "Rebirth.png",
    "symphonia" => "Symphonia.png",
    "vesperia" => "Vesperia.png",
    "xillia" => "Xillia.png",
    "xillia2" => "Xillia2.png",
    "zestiria" => "Zestiria.png",
);

/// "Tales of Destiny 2" -> "destiny2", "Tales of the Abyss" -> "abyss".
pub fn logo_key(name: &str) -> String {
    super::model::short_name(name)
        .split_whitespace()
        .collect::<String>()
        .to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_s_name_finds_its_logo() {
        for name in [
            "Tales of Destiny 2",
            "Tales of the Abyss",
            "Tales of Xillia 2",
        ] {
            assert!(logo(&logo_key(name)).is_some(), "{name}");
        }
        assert!(logo(&logo_key("Tales of Nothing")).is_none());
    }
}
