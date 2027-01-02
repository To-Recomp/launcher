# launcher

to-recomp/launcher

To Recomp Launcher: one place to install, prepare, configure and launch the recompilations of the main Tales of games. A native Rust application with a [GPUI](https://www.gpui.rs) interface. Each recomp stays usable standalone, and releases also work with RecompLauncher through a `recomplauncher.json` manifest.

Status: v0.3.0 (alpha). It fetches the game catalog, installs a game from a GitHub release (SHA-256 checked, `recomplauncher.json` validated), keeps one instance per platform with its own data folder and log, runs the release's prepare step with progress and cancel, shows the game's settings from its manifest and starts it. UI references are in `design/`.

Not affiliated with or endorsed by Bandai Namco Entertainment, Sony Interactive Entertainment, Nintendo or any game publisher or developer. This project contains no game files; you bring your own copy of the game.

Releases, checksums, the updater and the Fedora package: `docs/releasing.md`. Settings manifest: `docs/settings-manifest.md`. Game catalog: `docs/catalog.md`. Installations and instances: `docs/library.md`.

License: GPL v3 (`LICENSE`). Contributions: `CONTRIBUTING.md`.

## Development

Requirements: the Rust toolchain of `rust-toolchain.toml` (rustup installs it on first use) and, on Linux, the development files of fontconfig, Wayland, xkbcommon, xcb and D-Bus (Debian/Ubuntu: `pkg-config libfontconfig-dev libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libdbus-1-dev`; Fedora: `pkgconf-pkg-config fontconfig-devel wayland-devel libxkbcommon-devel libxkbcommon-x11-devel libxcb-devel dbus-devel`). To run it, a Vulkan loader and a GPU driver (`libvulkan1` / `vulkan-loader`). On Windows: the MSVC build tools and the Windows SDK. Node 26 is only needed for the tests of `scripts/`.

```
cargo run                      # the app
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test   # what CI runs
node --test scripts/           # the release scripts' tests
```

![Home screen](docs/screenshots/home.png)

## AI assistance

This project is developed with the help of AI coding assistants (large language models). A large part of the code, tests, documentation and issues is written by AI agents; the maintainer directs the work and reviews it. The result can still contain mistakes: check what matters to you before relying on it. Generated code is under the same licence as the rest of the repository.
