//! The launcher's folders. They are the ones the earlier (Tauri) releases used, so an update
//! finds the player's settings, games and logs where they were.

use std::path::PathBuf;

/// The bundle identifier the folders are named after.
pub const IDENTIFIER: &str = "org.torecomp.launcher";

#[derive(Debug, Clone)]
pub struct AppDirs {
    /// `launcher.json`.
    pub config: PathBuf,
    /// Games, the catalog and GitHub's answers.
    pub data: PathBuf,
    pub cache: PathBuf,
    /// Diagnostic files.
    pub log: PathBuf,
}

impl AppDirs {
    pub fn system() -> Result<AppDirs, String> {
        let find = |dir: Option<PathBuf>, what: &str| {
            dir.map(|d| d.join(IDENTIFIER))
                .ok_or_else(|| format!("Can't find the {what} folder of this user."))
        };
        Ok(AppDirs {
            config: find(dirs::config_dir(), "settings")?,
            data: find(dirs::data_dir(), "data")?,
            cache: find(dirs::cache_dir(), "cache")?,
            log: find(dirs::data_local_dir(), "local data")?.join("logs"),
        })
    }
}
