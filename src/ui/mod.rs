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

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use futures::channel::mpsc;
use futures::StreamExt;
use gpui_kit::component::scroll::ScrollbarMode;
use gpui_kit::component::{window_paddings, Theme as ComponentTheme, ThemeMode};
use gpui_kit::prelude::*;
use gpui_kit::{
    px, size, App, Bounds, Entity, KeyBinding, QuitMode, TitlebarOptions, WindowBounds,
    WindowDecorations, WindowOptions,
};

use crate::backend::Backend;
use crate::platform::tray;

use app::Launcher;

// Tab and Shift-Tab are handled by the root element (`shell.rs`): it has the window at hand.
gpui_kit::actions!(launcher, [FocusNext, FocusPrevious, Quit]);

type Window = Rc<RefCell<Option<gpui_kit::AnyWindowHandle>>>;

/// The size the page is designed for.
const WIDTH: f32 = 1100.;
const HEIGHT: f32 = 800.;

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
}

fn open(launcher: &Entity<Launcher>, window: &Window, cx: &mut App) {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(WIDTH), px(HEIGHT)),
            cx,
        ))),
        window_min_size: Some(size(px(WIDTH), px(650.))),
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
    let (launcher, window) = (launcher.clone(), window.clone());
    launcher.update(cx, |launcher, _| launcher.forget_window());
    let opening = gpui_kit::open_window(options, cx, move |os_window, cx| {
        os_window.set_window_title("To Recomp Launcher");
        let tray = launcher.clone();
        // With the notification area icon on, closing the window only takes it away.
        os_window.on_window_should_close(cx, move |_, cx| {
            if tray.read(cx).tray.is_none() {
                cx.quit();
            }
            true
        });
        os_window.on_next_frame(|window, _| {
            // Where the launcher draws its own shadow, that shadow is part of the window: grow
            // it so the page keeps its size.
            let margin = window_paddings(window);
            if margin.left + margin.top > px(0.) {
                window.resize(size(
                    px(WIDTH) + margin.left + margin.right,
                    px(HEIGHT) + margin.top + margin.bottom,
                ));
            }
        });
        let focus = launcher.read(cx).focus.clone();
        focus.focus(os_window, cx);
        launcher
    });
    cx.spawn(async move |_| match opening.await {
        Ok((handle, _)) => *window.borrow_mut() = Some(handle),
        Err(e) => {
            eprintln!("Can't open the window: {e}");
        }
    })
    .detach();
}

/// Brings the window back, opening one when it was closed to the notification area.
fn show(launcher: &Entity<Launcher>, window: &Window, cx: &mut App) {
    let existing = *window.borrow();
    let shown = existing.is_some_and(|handle| {
        handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    });
    if !shown {
        open(launcher, window, cx);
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
                KeyBinding::new("ctrl-q", Quit, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());

            let (commands, mut requests) = mpsc::unbounded();
            let launcher = cx.new(|cx| Launcher::new(backend, commands, cx));
            let window: Window = Rc::default();

            open(&launcher, &window, cx);
            cx.activate(true);

            cx.spawn(async move |cx| {
                while let Some(command) = requests.next().await {
                    cx.update(|cx| match command {
                        tray::Command::Show => show(&launcher, &window, cx),
                        tray::Command::Quit => cx.quit(),
                    });
                }
            })
            .detach();
        });
}
