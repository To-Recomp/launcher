mod backend;
mod catalog;
mod diagnostics;
mod fs_util;
mod i18n;
mod launcher_settings;
mod library;
mod net;
mod paths;
mod platform;
mod settings;
mod ui;
mod updater;

use std::sync::Arc;

pub fn run() {
    diagnostics::panic::install();
    let dirs = match paths::AppDirs::system() {
        Ok(dirs) => dirs,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    };
    diagnostics::panic::arm(dirs.log.clone(), diagnostics::app_scrub(&dirs));
    net::load(&dirs.config);
    let chosen = launcher_settings::language(&dirs.config).ok().flatten();
    i18n::start(chosen.as_deref());
    ui::run(Arc::new(backend::Backend::new(dirs)));
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_version_is_the_same_everywhere() {
        let spec = include_str!("../packaging/rpm/to-recomp-launcher.spec");
        let spec_version = spec
            .lines()
            .find_map(|line| line.strip_prefix("%global upstream_version"))
            .expect("%global upstream_version in the RPM spec")
            .trim();
        // release-please updates this line; the spec derives Version and Release from it
        // (1.2.3-rc.1 becomes Version 1.2.3, Release 0.rc.1).
        assert_eq!(spec_version, env!("CARGO_PKG_VERSION"));
    }
}
