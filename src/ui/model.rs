//! The catalog as the screens show it, and the choices made from it.

use crate::catalog::{Catalog, Maturity, State};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameState {
    NotInstalled,
    Installed,
    Ready,
}

/// One console of a game: the selector lists these, and an instance is one of them. `year` is when
/// the game came out on it (the game's first Japanese release when the catalog doesn't say).
#[derive(Debug, Clone, PartialEq)]
pub struct Platform {
    pub platform: String,
    pub state: State,
    pub maturity: Option<Maturity>,
    pub year: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub id: String,
    pub name: String,
    /// `owner/name` of the game's recomp repository, where its releases are.
    pub repository: String,
    pub year: u32,
    pub platforms: Vec<Platform>,
}

impl Game {
    /// Letters shown in place of artwork: "Tales of Symphonia" -> "S", "Tales of Destiny 2" ->
    /// "D2", "Tales of the Abyss" -> "A".
    pub fn initials(&self) -> String {
        let name = short_name(&self.name);
        let words: Vec<&str> = name.split_whitespace().collect();
        let first = words
            .first()
            .and_then(|w| w.chars().next())
            .unwrap_or('?')
            .to_uppercase()
            .to_string();
        match words.last() {
            Some(last) if words.len() > 1 && last.chars().all(|c| c.is_ascii_digit()) => {
                first + last
            }
            _ => first,
        }
    }

    /// The console a game opens on: the one it was last played on (if it is still playable), else
    /// the first playable one, else the most recent (the list is ordered that way).
    pub fn default_platform(&self, last_played: Option<&str>) -> Option<&Platform> {
        let playable = || self.platforms.iter().filter(|p| p.state == State::Playable);
        playable()
            .find(|p| Some(p.platform.as_str()) == last_played)
            .or_else(|| playable().next())
            .or_else(|| self.platforms.first())
    }

    /// Whether GitHub is worth asking about the game: a console that is only planned has no
    /// repository yet, so a game with nothing but planned consoles is never looked up.
    pub fn has_repository(&self) -> bool {
        self.platforms.iter().any(|p| p.state != State::Planned)
    }

    /// The console quick play starts: the one last played if it is ready, else the most recent
    /// ready one.
    pub fn quick_play(
        &self,
        is_ready: impl Fn(&Platform) -> bool,
        last_played: Option<&str>,
    ) -> Option<&Platform> {
        let ready = || self.platforms.iter().filter(|p| is_ready(p));
        ready()
            .find(|p| Some(p.platform.as_str()) == last_played)
            .or_else(|| ready().next())
    }
}

/// The game's name without its "Tales of (the)" prefix.
pub fn short_name(name: &str) -> &str {
    ["Tales of the ", "Tales of "]
        .into_iter()
        .find(|prefix| {
            name.get(..prefix.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
        })
        .map_or(name, |prefix| &name[prefix.len()..])
}

pub fn games(catalog: &Catalog) -> Vec<Game> {
    catalog
        .games
        .iter()
        .map(|g| {
            let mut platforms: Vec<Platform> = g
                .platforms
                .iter()
                .map(|p| Platform {
                    platform: p.platform.clone(),
                    state: p.state,
                    maturity: p.maturity,
                    year: p.release_year.unwrap_or(g.japan_release_year),
                })
                .collect();
            // Most recent first; the catalog's order breaks ties (the sort is stable).
            platforms.sort_by_key(|p| std::cmp::Reverse(p.year));
            Game {
                id: g.id.clone(),
                name: g.name.clone(),
                repository: g.repository.clone(),
                year: g.japan_release_year,
                platforms,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn platform(name: &str, state: State, year: u32) -> Platform {
        Platform {
            platform: name.into(),
            state,
            maturity: None,
            year,
        }
    }

    fn game(name: &str, platforms: Vec<Platform>) -> Game {
        Game {
            id: "g".into(),
            name: name.into(),
            repository: "a/b".into(),
            year: 2000,
            platforms,
        }
    }

    #[test]
    fn initials_skip_the_series_prefix_and_keep_the_number() {
        for (name, initials) in [
            ("Tales of Symphonia", "S"),
            ("Tales of Destiny 2", "D2"),
            ("Tales of the Abyss", "A"),
            ("tales of vesperia", "V"),
        ] {
            assert_eq!(game(name, vec![]).initials(), initials);
        }
    }

    #[test]
    fn a_game_opens_on_the_last_played_console_if_it_is_still_playable() {
        let g = game(
            "x",
            vec![
                platform("PS3", State::Planned, 2009),
                platform("PS2", State::Playable, 2004),
                platform("GameCube", State::Playable, 2003),
            ],
        );
        let chosen = |last| g.default_platform(last).map(|p| p.platform.as_str());
        assert_eq!(chosen(Some("GameCube")), Some("GameCube"));
        assert_eq!(chosen(Some("PS3")), Some("PS2"));
        assert_eq!(chosen(None), Some("PS2"));
        let planned = game("x", vec![platform("PS3", State::Planned, 2009)]);
        assert_eq!(
            planned.default_platform(None).map(|p| p.platform.as_str()),
            Some("PS3")
        );
        assert!(!planned.has_repository());
        assert!(g.has_repository());
    }

    #[test]
    fn quick_play_prefers_the_last_played_ready_console() {
        let g = game(
            "x",
            vec![
                platform("PS2", State::Playable, 2004),
                platform("GameCube", State::Playable, 2003),
            ],
        );
        let ready = |_: &Platform| true;
        assert_eq!(
            g.quick_play(ready, Some("GameCube")).unwrap().platform,
            "GameCube"
        );
        assert_eq!(g.quick_play(ready, None).unwrap().platform, "PS2");
        assert!(g.quick_play(|_| false, None).is_none());
    }
}
