//! Starting the launcher with the system. The entry has the name the Tauri releases gave it, so
//! one the player turned on keeps working and can still be turned off.

use auto_launch::{AutoLaunch, AutoLaunchBuilder, WindowsEnableMode};

const ENTRY: &str = "To Recomp Launcher";

/// Whether the launcher can be started with the system here.
pub fn supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "windows"))
}

fn launch() -> Result<AutoLaunch, String> {
    // An AppImage runs from a temporary mount: the entry must point at the file the player keeps.
    let path = match std::env::var("APPIMAGE") {
        Ok(path) if cfg!(target_os = "linux") => path,
        _ => std::env::current_exe()
            .map_err(|e| format!("Can't find the launcher's own program: {e}"))?
            .display()
            .to_string(),
    };
    AutoLaunchBuilder::new()
        .set_app_name(ENTRY)
        .set_app_path(&path)
        // The player's own entry, also when the launcher runs elevated.
        .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
        .build()
        .map_err(|e| format!("Can't set up starting with the system: {e}"))
}

pub fn enabled() -> Result<bool, String> {
    launch()?
        .is_enabled()
        .map_err(|e| format!("Can't read whether the launcher starts with the system: {e}"))
}

/// Resolves with what the system says afterwards.
pub fn set(on: bool) -> Result<bool, String> {
    let launch = launch()?;
    let done = if on {
        launch.enable()
    } else {
        launch.disable()
    };
    done.map_err(|e| format!("Can't change whether the launcher starts with the system: {e}"))?;
    enabled()
}
