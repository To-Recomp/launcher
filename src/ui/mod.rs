//! The window and its screens, drawn with GPUI.

mod app;
mod assets;
mod format;
mod game_settings;
mod home;
mod images;
mod keys;
mod launcher_settings;
mod model;
mod palette;
mod shell;
mod store;
mod theme;
mod widgets;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{window_paddings, Theme as ComponentTheme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    px, size, App, Bounds, Entity, KeyBinding, NoAction, QuitMode, TitlebarOptions, WindowBounds,
    WindowDecorations, WindowOptions,
};

use crate::backend::Backend;
use crate::i18n;
use crate::platform::tray;

use app::Launcher;

// Tab and Shift-Tab are handled by the root element (`shell.rs`): it has the window at hand.
gpui_kit::actions!(launcher, [FocusNext, FocusPrevious]);

/// Set while a window is on its way: a second click on the icon must not open another.
type Opening = Rc<Cell<bool>>;

/// The size the page is designed for.
const WIDTH: f32 = 1100.;
const HEIGHT: f32 = 800.;
const MIN_HEIGHT: f32 = 650.;
/// The shadow gpui-component draws inside a client-decorated window on Linux, on each side.
const SHADOW: f32 = if cfg!(target_os = "linux") { 20. } else { 0. };

/// The window's icon, which only X11 takes from the window itself.
#[cfg(target_os = "linux")]
fn icon() -> Option<Arc<image::RgbaImage>> {
    const ICON: &[u8] = include_bytes!("../../assets/app-icons/128x128.png");
    image::load_from_memory(ICON)
        .ok()
        .map(|image| Arc::new(image.into_rgba8()))
}

/// The library's inputs and scrollbars in the launcher's colors: slim bars that stay visible.
fn dress_components(cx: &mut App) {
    let tokens = theme::Theme::new(None);
    ComponentTheme::change(ThemeMode::Dark, None, cx);
    ComponentTheme::update(cx, |components| {
        components.font_family = assets::SANS.into();
        components.scrollbar_mode = ScrollbarMode::Always;
        components.scrollbar = gpui_kit::transparent_black();
        components.tokens.scrollbar_thumb = theme::alpha(tokens.muted, 0.4).into();
        components.tokens.scrollbar_thumb_hover = tokens.accent.into();
        components.background = tokens.bg;
        components.foreground = tokens.text;
        components.input = tokens.border;
        components.ring = tokens.accent;
        components.caret = tokens.text;
    });
    ComponentTheme::sync_base(cx);
    gpui_kit::component::set_locale(i18n::locale());
}

fn open(launcher: &Entity<Launcher>, opening: &Opening, cx: &mut App) {
    // Where the previous window was, when it was closed to the notification area.
    let previous = launcher.read(cx).window_bounds;
    let bounds = previous.unwrap_or_else(|| {
        WindowBounds::Windowed(Bounds::centered(None, size(px(WIDTH), px(HEIGHT)), cx))
    });
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(WIDTH + 2. * SHADOW), px(MIN_HEIGHT + 2. * SHADOW))),
        #[cfg(target_os = "linux")]
        icon: icon(),
        // The launcher draws its own title bar.
        titlebar: Some(TitlebarOptions {
            title: Some("To Recomp Launcher".into()),
            appears_transparent: true,
            ..Default::default()
        }),
        window_decorations: Some(WindowDecorations::Client),
        app_id: Some(crate::paths::IDENTIFIER.to_string()),
        ..Default::default()
    };
    let (launcher, done) = (launcher.clone(), opening.clone());
    opening.set(true);
    launcher.update(cx, |launcher, cx| launcher.forget_window(cx));
    let window = gpui_kit::open_window(options, cx, move |os_window, cx| {
        os_window.set_window_title("To Recomp Launcher");
        let tray = launcher.clone();
        // With the notification area icon on, closing the window only takes it away.
        os_window.on_window_should_close(cx, move |_, cx| {
            if tray.read(cx).tray.is_none() {
                cx.quit();
            }
            true
        });
        // A window opened again keeps the size it had, shadow included.
        if previous.is_none() {
            os_window.on_next_frame(|window, _| {
                // Where the launcher draws its own shadow, that shadow is part of the window:
                // grow it so the page keeps its size.
                let margin = window_paddings(window);
                if margin.left + margin.top > px(0.) {
                    window.resize(size(
                        px(WIDTH) + margin.left + margin.right,
                        px(HEIGHT) + margin.top + margin.bottom,
                    ));
                }
            });
        }
        launcher.update(cx, |launcher, cx| {
            launcher.window = Some(os_window.window_handle());
            cx.observe_window_bounds(os_window, |launcher, window, _| {
                launcher.window_bounds = Some(window.window_bounds());
            })
            .detach();
            cx.observe_window_activation(os_window, |launcher, window, cx| {
                if !window.is_window_active() {
                    launcher.window_deactivated();
                    cx.notify();
                }
            })
            .detach();
        });
        let focus = launcher.read(cx).focus.clone();
        focus.focus(os_window, cx);
        launcher
    });
    cx.spawn(async move |_| {
        if let Err(e) = window.await {
            eprintln!("Can't open the window: {e}");
        }
        done.set(false);
    })
    .detach();
}

/// Brings the window back, opening one when it was closed to the notification area.
fn show(launcher: &Entity<Launcher>, opening: &Opening, cx: &mut App) {
    let existing = launcher.read(cx).window;
    let shown = existing.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    });
    if !shown && !opening.get() {
        open(launcher, opening, cx);
    }
}

pub fn run(backend: Arc<Backend>) {
    gpui_kit::application()
        .with_assets(assets::Assets)
        // Closing the window doesn't quit by itself: see `on_window_should_close`.
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            gpui_kit::init(cx);
            if let Err(e) = assets::add_fonts(cx) {
                eprintln!("Can't load the launcher's fonts: {e}");
            }
            dress_components(cx);

            cx.bind_keys([
                KeyBinding::new("tab", FocusNext, None),
                KeyBinding::new("shift-tab", FocusPrevious, None),
                // A key binding being captured takes Tab itself.
                KeyBinding::new("tab", NoAction {}, Some("KeyCapture")),
                KeyBinding::new("shift-tab", NoAction {}, Some("KeyCapture")),
            ]);

            let (commands, mut requests) = mpsc::unbounded();
            let launcher = cx.new(|cx| Launcher::new(backend, commands, cx));
            let opening = Opening::default();

            open(&launcher, &opening, cx);
            cx.activate(true);

            cx.spawn(async move |cx| {
                while let Some(command) = requests.next().await {
                    cx.update(|cx| match command {
                        tray::Command::Show => show(&launcher, &opening, cx),
                        tray::Command::Quit => cx.quit(),
                    });
                }
            })
            .detach();
        });
}
