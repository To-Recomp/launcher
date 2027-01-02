//! "Update launcher": in-app updates.
//!
//! The format is the one the Tauri releases used (`latest.json` next to the assets, each asset
//! signed with minisign and the signature and public key base64-encoded), so an installation of
//! an earlier release updates to this one and this one to the next.
//!
//! Only builds made by the release workflow have it (`updater` feature plus the signing public
//! key at build time). Even then it is offered only where the running program can be replaced:
//! an AppImage, or a Windows installation made by the installer. Portable ZIPs, the Linux
//! tarball and the Fedora package are updated by downloading or by `dnf`.

use std::path::Path;

pub fn self_update_supported(os: &str, running_appimage: bool, has_uninstaller: bool) -> bool {
    match os {
        "linux" => running_appimage,
        "windows" => has_uninstaller,
        _ => false,
    }
}

/// Whether the "Update launcher" button should be offered.
pub fn available() -> bool {
    if !cfg!(feature = "updater") {
        return false;
    }
    let has_uninstaller = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("uninstall.exe")))
        .is_some_and(|path| Path::new(&path).exists());
    self_update_supported(
        std::env::consts::OS,
        std::env::var_os("APPIMAGE").is_some(),
        has_uninstaller,
    )
}

#[cfg(feature = "updater")]
pub use online::{check, install};
/// A newer release.
#[cfg(any(feature = "updater", test))]
pub use protocol::Update;

#[cfg(not(feature = "updater"))]
mod offline {
    /// A newer release. This build has no self-update, so none is ever found.
    #[cfg(not(test))]
    pub struct Update {
        pub version: String,
    }

    pub fn check(_prerelease: bool) -> Result<Option<super::Update>, String> {
        Err("This build has no self-update.".to_string())
    }

    pub fn install(_update: &super::Update) -> Result<(), String> {
        Err("This build has no self-update.".to_string())
    }
}
#[cfg(all(not(feature = "updater"), not(test)))]
pub use offline::Update;
#[cfg(not(feature = "updater"))]
pub use offline::{check, install};

/// `latest.json`, the choice of release and the signature check: everything that doesn't touch
/// the running program.
#[cfg(any(feature = "updater", test))]
mod protocol {
    use std::collections::HashMap;

    use base64::Engine;
    use serde::Deserialize;

    #[derive(Debug, Clone, PartialEq)]
    pub struct Update {
        pub version: String,
        pub url: String,
        pub signature: String,
    }

    #[derive(Debug, Deserialize)]
    struct Latest {
        version: String,
        platforms: HashMap<String, Platform>,
    }

    #[derive(Debug, Deserialize)]
    struct Platform {
        signature: String,
        url: String,
    }

    #[derive(Debug, Deserialize)]
    pub struct ApiRelease {
        #[serde(default)]
        pub draft: bool,
        #[serde(default)]
        pub assets: Vec<ApiAsset>,
    }

    #[derive(Debug, Deserialize)]
    pub struct ApiAsset {
        pub name: String,
        pub browser_download_url: String,
    }

    /// The `latest.json` of the newest release that has one, pre-releases included. GitHub's own
    /// `releases/latest` link never points at a pre-release, which is why it can't be used for
    /// that channel.
    pub fn newest_latest_json(releases: &[ApiRelease]) -> Option<&str> {
        releases
            .iter()
            .filter(|r| !r.draft)
            .find_map(|r| r.assets.iter().find(|a| a.name == "latest.json"))
            .map(|a| a.browser_download_url.as_str())
    }

    /// The update `latest` (a `latest.json`) offers to `current` on `platform`
    /// (`linux-x86_64`, `windows-x86_64`); `None` when it isn't newer.
    pub fn newer(latest: &str, current: &str, platform: &str) -> Result<Option<Update>, String> {
        let mut latest: Latest = serde_json::from_str(latest)
            .map_err(|e| format!("The update description is unreadable: {e}"))?;
        let parse = |v: &str| {
            semver::Version::parse(v.trim_start_matches('v'))
                .map_err(|e| format!("Not a version: {v}: {e}"))
        };
        if parse(&latest.version)? <= parse(current)? {
            return Ok(None);
        }
        let found = latest.platforms.remove(platform).ok_or_else(|| {
            format!(
                "Release {} has no download for this system.",
                latest.version
            )
        })?;
        Ok(Some(Update {
            version: latest.version,
            url: found.url,
            signature: found.signature,
        }))
    }

    /// Checks `data` against its signature and the release key, both base64 minisign files.
    pub fn verify(data: &[u8], signature: &str, public_key: &str) -> Result<(), String> {
        let text = |encoded: &str| {
            base64::engine::general_purpose::STANDARD
                .decode(encoded.trim())
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .ok_or_else(|| "The update's signature is unreadable.".to_string())
        };
        let bad = |e: minisign_verify::Error| format!("The update isn't correctly signed: {e}");
        let key = minisign_verify::PublicKey::decode(&text(public_key)?).map_err(bad)?;
        let signature = minisign_verify::Signature::decode(&text(signature)?).map_err(bad)?;
        key.verify(data, &signature, true).map_err(bad)
    }
}

#[cfg(feature = "updater")]
mod online {
    use std::path::PathBuf;
    use std::process::Command;
    use std::time::Duration;

    use ureq::tls::{RootCerts, TlsConfig};

    use super::protocol::{self, ApiRelease, Update};

    const REPOSITORY: &str = "To-Recomp/launcher";
    const DEFAULT_API: &str = "https://api.github.com";
    /// The releases listing is only read to find the newest pre-release's `latest.json`.
    const API_ENV: &str = "TO_RECOMP_GITHUB_API";
    /// Base64 of the minisign public key file, given to the release build.
    const PUBLIC_KEY: Option<&str> = option_env!("UPDATER_PUBKEY");
    const MAX_DOWNLOAD: u64 = 500 * 1024 * 1024;
    const USER_AGENT: &str = concat!("to-recomp-launcher/", env!("CARGO_PKG_VERSION"));

    fn get(
        url: &str,
        timeout: Option<Duration>,
    ) -> Result<ureq::http::Response<ureq::Body>, String> {
        // The system's certificates too: a proxy that inspects TLS signs with its own.
        let tls = TlsConfig::builder()
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = crate::net::agent_builder()?
            .tls_config(tls)
            .timeout_global(timeout)
            .build()
            .into();
        let mut request = agent.get(url).header("User-Agent", USER_AGENT);
        if url.contains("/repos/") {
            request = request.header("Accept", "application/vnd.github+json");
        }
        request
            .call()
            .map_err(|e| format!("Update check failed: {e}"))
    }

    fn text(url: &str) -> Result<String, String> {
        get(url, Some(Duration::from_secs(30)))?
            .body_mut()
            .read_to_string()
            .map_err(|e| format!("Update check failed: {e}"))
    }

    /// Looks for a newer release on the chosen channel, without installing it.
    pub fn check(prerelease: bool) -> Result<Option<Update>, String> {
        if !super::available() {
            return Err("This installation is updated outside the launcher.".to_string());
        }
        let mut url =
            format!("https://github.com/{REPOSITORY}/releases/latest/download/latest.json");
        if prerelease {
            let api = std::env::var(API_ENV).unwrap_or_else(|_| DEFAULT_API.to_string());
            let listing = text(&format!("{api}/repos/{REPOSITORY}/releases?per_page=10"))
                .map_err(|e| format!("Can't look for pre-releases: {e}"))?;
            let releases: Vec<ApiRelease> = serde_json::from_str(&listing)
                .map_err(|e| format!("GitHub's answer is unreadable: {e}"))?;
            // No release carries one yet: the stable address is the only place left to look.
            if let Some(found) = protocol::newest_latest_json(&releases) {
                url = found.to_string();
            }
        }
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        protocol::newer(&text(&url)?, env!("CARGO_PKG_VERSION"), &platform)
    }

    /// Downloads, checks and installs `update`, then starts it. The caller quits on `Ok`.
    pub fn install(update: &Update) -> Result<(), String> {
        let key = PUBLIC_KEY.ok_or("This build has no release key.")?;
        let data = get(&update.url, None)?
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .read_to_vec()
            .map_err(|e| format!("Update failed: {e}"))?;
        protocol::verify(&data, &update.signature, key)?;
        replace(&data)
    }

    /// Writes the new AppImage over the running one and starts it.
    #[cfg(unix)]
    fn replace(data: &[u8]) -> Result<(), String> {
        use std::os::unix::fs::PermissionsExt;

        let target = std::env::var_os("APPIMAGE")
            .map(PathBuf::from)
            .ok_or("This installation is updated outside the launcher.")?;
        let fail = |e: std::io::Error| format!("Update failed: {e}");
        // Next to the target, so the rename stays on one filesystem and is atomic.
        let new = target.with_extension("new");
        std::fs::write(&new, data).map_err(fail)?;
        std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
        std::fs::rename(&new, &target).map_err(fail)?;
        Command::new(&target).spawn().map_err(fail)?;
        Ok(())
    }

    /// Runs the installer, which replaces the launcher and starts it again.
    #[cfg(windows)]
    fn replace(data: &[u8]) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("Update failed: {e}");
        let setup: PathBuf = std::env::temp_dir().join("To-Recomp-Launcher-setup.exe");
        std::fs::write(&setup, data).map_err(fail)?;
        // Passive, restart afterwards, this is an update (see packaging/windows/installer.nsi).
        Command::new(&setup)
            .args(["/P", "/R", "/UPDATE"])
            .spawn()
            .map_err(fail)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::*;
    use super::*;

    #[test]
    fn only_installs_the_updater_can_replace_are_offered_updates() {
        assert!(self_update_supported("linux", true, false));
        assert!(!self_update_supported("linux", false, false)); // tarball or Fedora package
        assert!(self_update_supported("windows", false, true)); // installed with the installer
        assert!(!self_update_supported("windows", false, false)); // portable ZIP
        assert!(!self_update_supported("macos", true, true));
    }

    fn release(draft: bool, assets: &[&str]) -> ApiRelease {
        ApiRelease {
            draft,
            assets: assets
                .iter()
                .map(|name| ApiAsset {
                    name: name.to_string(),
                    browser_download_url: format!("https://example.test/{name}"),
                })
                .collect(),
        }
    }

    #[test]
    fn the_prerelease_channel_follows_the_newest_release_that_has_an_update_file() {
        let releases = [
            release(true, &["latest.json"]), // a draft is not published
            release(false, &["notes.txt"]),  // unsigned: no updater entry
            release(false, &["latest.json"]),
            release(false, &["latest.json", "x"]), // older
        ];
        assert_eq!(
            newest_latest_json(&releases),
            Some("https://example.test/latest.json")
        );
        assert_eq!(newest_latest_json(&releases[..2]), None);
    }

    /// The shape `scripts/make-latest-json.mjs` writes.
    const LATEST: &str = r#"{ "version": "0.4.0", "platforms": {
        "linux-x86_64": { "signature": "c2ln", "url": "https://example.test/a.AppImage" } } }"#;

    #[test]
    fn only_a_newer_version_is_an_update() {
        let found = newer(LATEST, "0.3.0", "linux-x86_64").unwrap().unwrap();
        assert_eq!(found.version, "0.4.0");
        assert_eq!(found.url, "https://example.test/a.AppImage");
        assert_eq!(newer(LATEST, "0.4.0", "linux-x86_64").unwrap(), None);
        assert_eq!(newer(LATEST, "1.0.0", "linux-x86_64").unwrap(), None);
        // A release candidate sorts before its release.
        assert!(newer(LATEST, "0.4.0-rc.1", "linux-x86_64")
            .unwrap()
            .is_some());
        assert!(newer(LATEST, "0.3.0", "windows-x86_64").is_err());
    }

    /// Key and signature made by `tauri signer generate` / `tauri signer sign`, which signed the
    /// releases the installed launchers have to keep accepting.
    #[test]
    fn a_signature_of_the_tauri_signer_is_checked_against_the_payload() {
        let payload = include_bytes!("../testdata/updater/payload.txt");
        let signature = include_str!("../testdata/updater/payload.txt.sig");
        let key = include_str!("../testdata/updater/key.pub");
        assert_eq!(verify(payload, signature, key), Ok(()));
        assert!(verify(b"tampered", signature, key).is_err());
        assert!(verify(payload, "bm90IGEgc2lnbmF0dXJl", key).is_err());
    }
}
