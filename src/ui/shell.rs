//! The window: sidebar, title bar, page, footer, and what floats over them.

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::Theme as ComponentTheme;
use gpui_kit::prelude::*;
use gpui_kit::{
    div, img, point, px, relative, svg, AnyElement, App, Context, Decorations, FocusHandle,
    FontWeight, HighlightStyle, Hsla, ImageSource, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, Role, SharedString, Stateful, StyledText, Subscription, Svg, Window,
    WindowControlArea,
};

use crate::i18n::{t, tf};

use super::app::{Launcher, UpdateState, View, LAUNCHER_VERSION};
use super::assets;
use super::model::{Game, GameState};
use super::theme::{alpha, color, gradient, mix, Theme};
use super::widgets::{button, icon, outline, pill, selectable, tooltip};
use super::{FocusNext, FocusPrevious};

const TITLE_BAR: f32 = 48.;

/// The handle of a scrolling area, which holds the focus after a click inside it: the scrolling
/// keys then move that area. The same key gives the same handle while it is asked for each frame.
pub(super) fn scroll_focus(key: &'static str, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
}

/// An icon that takes another color while the pointer is over the box named `group`.
pub(super) fn hover_icon(
    name: &'static str,
    size: f32,
    color: Hsla,
    group: impl Into<SharedString>,
    hover: Hsla,
) -> Svg {
    svg()
        .path(format!("lucide/{name}.svg"))
        .size(px(size))
        .flex_none()
        .text_color(color)
        .group_hover(group, move |s| s.text_color(hover))
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.load_missing(cx);
        let palette = match self.view {
            View::Launcher => None,
            View::Game | View::Settings => self
                .game()
                .map(|g| g.name.clone())
                .and_then(|name| self.images.info(&name))
                .and_then(|info| info.palette),
        };
        let theme = Theme::new(palette);
        // The library's scrollbars and inputs follow the game's accent.
        let synced = window.use_keyed_state("component-accent", cx, |_, _| Theme::new(None).accent);
        if *synced.read(cx) != theme.accent {
            let accent = theme.accent;
            synced.update(cx, |synced, _| *synced = accent);
            ComponentTheme::update(cx, |components| {
                components.tokens.scrollbar_thumb_hover = accent.into();
                components.ring = accent;
            });
            ComponentTheme::sync_base(cx);
        }
        // A focused control that leaves the screen would leave Tab and Escape with no target.
        let watch = window.use_keyed_state("focus-lost", cx, |_, _| None::<Subscription>);
        if watch.read(cx).is_none() {
            let subscription = cx.on_focus_lost(window, |this, window, cx| {
                let target = window
                    .focus_lost_restore_target(cx)
                    .unwrap_or_else(|| this.focus.clone());
                window.focus(&target, cx);
            });
            watch.update(cx, |watch, _| *watch = Some(subscription));
        }
        let areas = ["sidebar-focus", "log-focus", "preview-focus"]
            .map(|key| scroll_focus(key, window, cx));

        let page = match self.view {
            View::Launcher => self.launcher_settings_page(&theme, window, cx),
            View::Game | View::Settings => match self.current() {
                None => div()
                    .p(px(32.))
                    .text_color(theme.muted)
                    .child(t("shell.app.pickGame"))
                    .into_any_element(),
                Some((game, platform)) if self.view == View::Game => {
                    self.home_page(&theme, &game, platform.as_ref(), window, cx)
                }
                Some((game, platform)) => {
                    self.game_settings_page(&theme, &game, platform.as_ref(), window, cx)
                }
            },
        };

        let glow = theme.glow.map(|color| self.images.glow(color));
        let main = div()
            .id("main")
            .role(Role::Main)
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .relative()
            // Page background: three colors, which takes two two-color gradients.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(relative(0.6))
                    .bg(gradient(180., theme.page_top, theme.page_mid)),
            )
            .child(
                div()
                    .absolute()
                    .top(relative(0.6))
                    .left_0()
                    .w_full()
                    .h(relative(0.4))
                    .bg(gradient(180., theme.page_mid, theme.bg)),
            )
            .when_some(glow, |d, glow| {
                d.child(
                    img(ImageSource::Render(glow))
                        .absolute()
                        .top_0()
                        .right_0()
                        .w(px(720.))
                        .h(px(420.)),
                )
            })
            .child(self.title_bar(&theme, window, cx))
            .children(self.crash_banner(&theme, window, cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("page")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.main_scroll)
                            .child(page),
                    )
                    .vertical_scrollbar(&self.main_scroll),
            )
            .child(
                div()
                    .id("footer")
                    .role(Role::ContentInfo)
                    .relative()
                    .flex_none()
                    .px(px(32.))
                    .py(px(16.))
                    .text_size(px(11.))
                    .text_color(theme.muted)
                    .child(t("shell.nonAffiliation")),
            );

        let sidebar = self.sidebar(&theme, window, cx);
        let confirm = self.confirm_dialog(&theme, window, cx);
        let diagnostic = self.diagnostic_dialog(&theme, window, cx);
        div()
            .id("app")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &FocusNext, window, cx| window.focus_next(cx)))
            .on_action(cx.listener(|_, _: &FocusPrevious, window, cx| window.focus_prev(cx)))
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                if e.keystroke.key == "escape" && this.open.is_some() {
                    this.open = None;
                    cx.notify();
                } else if this.scroll_by_key(&e.keystroke, &areas, window, cx) {
                    window.prevent_default();
                    cx.notify();
                }
            }))
            .flex()
            .size_full()
            .relative()
            .font_family(assets::SANS)
            .text_size(px(14.))
            // What a browser calls `normal` for Inter.
            .line_height(relative(1.21))
            .text_color(theme.text)
            .bg(theme.bg)
            .child(sidebar)
            .child(main)
            .children(confirm)
            .children(diagnostic)
    }
}

impl Launcher {
    /// Arrows, Page Up and Down, Space, Home and End scroll the area holding the focus, else the
    /// page. `areas` are the sidebar's, the log's and the diagnostic preview's handles.
    fn scroll_by_key(
        &self,
        keystroke: &Keystroke,
        areas: &[FocusHandle; 3],
        window: &Window,
        cx: &App,
    ) -> bool {
        let modifiers = keystroke.modifiers;
        if modifiers.control
            || modifiers.alt
            || modifiers.platform
            || self.open.is_some()
            || self.listening.is_some()
            || self.confirm.is_some()
            || window.context_stack().iter().any(|c| c.contains("Input"))
        {
            return false;
        }
        let [sidebar, log, preview] = areas;
        let in_preview = preview.contains_focused(window, cx);
        if self.store.diagnostic.is_some() && !in_preview {
            return false;
        }
        let in_log = log.contains_focused(window, cx);
        // Space presses a focused control, so it only scrolls where there is none.
        if keystroke.key == "space"
            && !in_preview
            && !in_log
            && window
                .focused(cx)
                .is_some_and(|f| f != self.focus && f != *sidebar)
        {
            return false;
        }
        let scroll = if in_preview {
            &self.preview_scroll
        } else if in_log {
            &self.log_scroll
        } else if sidebar.contains_focused(window, cx) {
            &self.sidebar_scroll
        } else {
            &self.main_scroll
        };
        let (offset, end) = (scroll.offset(), -scroll.max_offset().y);
        let page = scroll.bounds().size.height * 0.875;
        let line = px(40.);
        let y = match keystroke.key.as_str() {
            "up" => offset.y + line,
            "down" => offset.y - line,
            "pageup" => offset.y + page,
            "pagedown" => offset.y - page,
            "space" if modifiers.shift => offset.y + page,
            "space" => offset.y - page,
            "home" => px(0.),
            "end" => end,
            _ => return false,
        };
        scroll.set_offset(point(offset.x, y.max(end).min(px(0.))));
        true
    }

    fn title_bar(&mut self, theme: &Theme, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        // Where the system draws its own title bar (X11 without a compositor), a second set of
        // window controls would only double it.
        let decorated =
            cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server);
        let bar = div()
            .id("title-bar")
            .role(Role::Banner)
            .relative()
            .flex()
            .flex_none()
            .justify_end()
            .items_center()
            .h(px(TITLE_BAR))
            .pr(px(12.))
            .gap(px(4.));
        if decorated {
            return bar.into_any_element();
        }
        let muted = theme.muted;
        type Run = Box<dyn Fn(&mut Window, &mut App)>;
        let control = |id: &'static str,
                       area: WindowControlArea,
                       label: &'static str,
                       glyph: &'static str,
                       size: f32,
                       hover: Hsla,
                       hover_text: Hsla,
                       run: Run| {
            button(theme, id, label, false, move |window, cx| {
                // Windows minimizes, restores and closes from its own hit test, which a click
                // that is stopped never reaches.
                if cfg!(windows) && !window.last_input_was_keyboard() {
                    cx.propagate();
                } else {
                    run(window, cx);
                }
            })
            // Windows' own hit test (snap layouts).
            .window_control_area(area)
            .occlude()
            .group(id)
            .w(px(36.))
            .h(px(32.))
            .rounded(px(8.))
            .hover(move |s| s.bg(hover))
            // Pressing a button doesn't drag the window.
            .when(!cfg!(windows), |d| {
                d.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            })
            .child(hover_icon(glyph, size, muted, id, hover_text))
        };
        let accent = alpha(theme.accent, 0.16);
        let entity = cx.entity();
        // Windows drags and maximizes the bar itself; elsewhere the launcher asks for it.
        bar.window_control_area(WindowControlArea::Drag)
            .when(!cfg!(windows), |d| {
                d.on_mouse_down(MouseButton::Left, |e: &MouseDownEvent, window, _| {
                    if e.click_count == 2 {
                        window.zoom_window();
                    } else {
                        window.start_window_move();
                    }
                })
            })
            .child(control(
                "minimize",
                WindowControlArea::Min,
                t("shell.titleBar.minimize"),
                "minus",
                16.,
                accent,
                theme.text,
                Box::new(|window, _| window.minimize_window()),
            ))
            .child(control(
                "maximize",
                WindowControlArea::Max,
                t("shell.titleBar.maximize"),
                "square",
                14.,
                accent,
                theme.text,
                Box::new(|window, _| window.zoom_window()),
            ))
            .child(control(
                "close",
                WindowControlArea::Close,
                t("shell.titleBar.close"),
                "x",
                16.,
                theme.primary,
                gpui_kit::white(),
                Box::new(move |window, cx| {
                    // With the notification area icon on, closing only takes the window away.
                    if entity.read(cx).tray.is_some() {
                        window.remove_window();
                    } else {
                        cx.quit();
                    }
                }),
            ))
            .into_any_element()
    }

    fn crash_banner(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let crash = self.store.crash.as_ref()?;
        // Kept as long as the banner shows, whatever page is open.
        let copied = window.use_keyed_state("crash-copied", cx, |_, _| None::<Result<(), String>>);
        let note = match copied.read(cx) {
            Some(Ok(())) => format!(" {}", t("game.crash.copied")),
            Some(Err(e)) => format!(" {e}"),
            None => String::new(),
        };
        let text = crash.text.clone();
        let view = cx.listener(|this, _: &(), _, cx| {
            this.view_crash();
            cx.notify();
        });
        let copy = cx.listener(move |this, _: &(), _, cx| {
            let result = this.copy(text.clone(), cx);
            copied.update(cx, |copied, _| *copied = Some(result));
            cx.notify();
        });
        let dismiss = cx.listener(|this, _: &(), _, cx| {
            this.dismiss_crash();
            cx.notify();
        });
        Some(
            div()
                .id("crash")
                .role(Role::Alert)
                .relative()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .mx(px(32.))
                .mt(px(12.))
                .px(px(16.))
                .py(px(12.))
                .border_1()
                .border_color(alpha(color(0xc8302c), 0.6))
                .rounded(px(12.))
                .bg(alpha(color(0xc8302c), 0.15))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .child(t("game.crash.title")),
                        )
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(theme.muted)
                                .child(format!("{}{note}", t("game.crash.saved"))),
                        ),
                )
                .child(outline(
                    theme,
                    "crash-view",
                    t("game.crash.view"),
                    move |w, cx| view(&(), w, cx),
                ))
                .child(outline(
                    theme,
                    "crash-copy",
                    t("game.crash.copy"),
                    move |w, cx| copy(&(), w, cx),
                ))
                .child(
                    button(
                        theme,
                        "crash-dismiss",
                        t("game.crash.dismiss"),
                        false,
                        move |w, cx| dismiss(&(), w, cx),
                    )
                    .px(px(8.))
                    .text_size(px(18.))
                    .text_color(theme.muted)
                    .child("×"),
                )
                .into_any_element(),
        )
    }

    fn sidebar_item(
        &mut self,
        theme: &Theme,
        game: &Game,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Each item tints itself with its own game's colors, so hovering shows that game's, not
        // the selected one's.
        let accent = self
            .images
            .info(&game.name)
            .and_then(|info| info.palette)
            .map_or_else(|| Theme::new(None).accent, |p| Theme::new(Some(p)).accent);
        let group = SharedString::from(format!("game-{}", game.id));
        let select = {
            let id = game.id.clone();
            cx.listener(move |this, _: &(), _, cx| this.select(&id, cx))
        };
        let play = {
            let id = game.id.clone();
            cx.listener(move |this, _: &(), _, cx| {
                this.quick_play(&id, cx);
                cx.notify();
            })
        };
        let ready = self.store.game_state(&game.id) == GameState::Ready;
        let focus = window
            .use_keyed_state(
                SharedString::from(format!("item-focus-{}", game.id)),
                cx,
                |_, cx| cx.focus_handle().tab_stop(true).tab_index(0),
            )
            .read(cx)
            .clone();
        // Keyboard focus outlines the whole row, in its own shape and color.
        let focused = focus.is_focused(window) && window.last_input_was_keyboard();
        let item = button(
            theme,
            SharedString::from(format!("item-{}", game.id)),
            game.name.clone(),
            false,
            move |w, cx| select(&(), w, cx),
        )
        .track_focus(&focus)
        .focus_visible(|s| s)
        .aria_selected(selected)
        .justify_start()
        .flex_1()
        .min_w_0()
        .gap(px(12.))
        .pl(px(16.))
        .py(px(8.))
        .rounded(px(12.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(44.))
                .rounded(px(8.))
                .bg(theme.surface_raised)
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(game.initials()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(game.name.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(game.year.to_string()),
                ),
        );
        let item = tooltip(item, game.name.clone());
        div()
            .id(group.clone())
            .group(group.clone())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .pr(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .hover(move |s| s.bg(alpha(accent, 0.10)))
            .when(selected, |d| {
                d.bg(alpha(accent, 0.16)).border_color(alpha(accent, 0.30))
            })
            .child(
                div()
                    .absolute()
                    .left(px(-1.))
                    .top(px(14.))
                    .bottom(px(14.))
                    .w(px(3.))
                    .rounded(px(2.))
                    .when(selected || focused, |d| d.bg(accent))
                    .group_hover(group, move |s| s.bg(accent)),
            )
            .when(focused, |d| {
                d.child(
                    div()
                        .absolute()
                        .top(px(-5.))
                        .left(px(-5.))
                        .right(px(-5.))
                        .bottom(px(-5.))
                        .border_2()
                        .border_color(accent)
                        .rounded(px(16.)),
                )
            })
            .child(item)
            // A separate button, so a click plays without opening the game's page first.
            .when(ready, |d| {
                let label = tf("shell.sidebar.quickPlay", &[("game", &game.name)]);
                let hover = mix(theme.accent, theme.surface_alt, 0.18);
                let play = button(
                    theme,
                    SharedString::from(format!("play-{}", game.id)),
                    label.clone(),
                    false,
                    move |w, cx| play(&(), w, cx),
                )
                .size(px(34.))
                .rounded(px(8.))
                .border_1()
                .border_color(alpha(theme.accent, 0.4))
                .bg(theme.surface_alt)
                .hover(move |s| s.bg(hover))
                .child(icon("play", 18., theme.accent));
                d.child(tooltip(play, label))
            })
            .into_any_element()
    }

    /// As wide as its longest row (a game that can be played has a button beside its name),
    /// within bounds.
    fn sidebar_width(&self, window: &Window) -> f32 {
        // Around a name: list padding, row border and padding, badge and gap.
        const AROUND: f32 = 16. + 2. + 16. + 44. + 12. + 12.;
        // The quick play button and its gap.
        const PLAY: f32 = 34. + 8.;
        let font = gpui_kit::Font {
            weight: FontWeight::SEMIBOLD,
            ..gpui_kit::font(assets::SANS)
        };
        if self.catalog.is_empty() {
            // The message in place of the list, with its margins.
            let text = t(if self.loading {
                "shell.sidebar.loading"
            } else {
                "shell.sidebar.unavailable"
            });
            let run = gpui_kit::TextRun {
                len: text.len(),
                font: gpui_kit::font(assets::SANS),
                color: gpui_kit::black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let line = window
                .text_system()
                .shape_line(text.into(), px(14.), &[run], None);
            return (f32::from(line.width).ceil() + 16. + 32.).clamp(240., 360.);
        }
        self.catalog
            .iter()
            .map(|game| {
                let run = gpui_kit::TextRun {
                    len: game.name.len(),
                    font: font.clone(),
                    color: gpui_kit::black(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let name = window
                    .text_system()
                    .shape_line(game.name.clone().into(), px(14.), &[run], None)
                    .width;
                let ready = self.store.game_state(&game.id) == GameState::Ready;
                AROUND + f32::from(name).ceil() + if ready { PLAY } else { 0. }
            })
            .fold(240., f32::max)
            .min(360.)
    }

    fn sidebar(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let width = self.sidebar_width(window);
        let catalog = self.catalog.clone();
        let selected = (self.view != View::Launcher)
            .then(|| self.game().map(|g| g.id.clone()))
            .flatten();
        let items: Vec<AnyElement> = catalog
            .iter()
            .map(|game| {
                let selected = selected.as_ref() == Some(&game.id);
                self.sidebar_item(theme, game, selected, window, cx)
            })
            .collect();

        let note = self
            .catalog_error
            .clone()
            .filter(|_| !self.loading)
            .map(|error| {
                let retry = cx.listener(|this, _: &(), _, cx| {
                    this.load_catalog(cx);
                    cx.notify();
                });
                let saved = if catalog.is_empty() {
                    ""
                } else {
                    t("shell.sidebar.savedList")
                };
                div()
                    .id("catalog-note")
                    .role(Role::Status)
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(theme.border)
                    .text_size(px(11.))
                    .text_color(theme.muted)
                    .child(div().flex_1().min_w_0().child(format!("{saved}{error}")))
                    .child(
                        outline(theme, "retry", t("shell.sidebar.retry"), move |w, cx| {
                            retry(&(), w, cx)
                        })
                        .px(px(8.))
                        .py(px(2.))
                        .text_size(px(11.))
                        .text_color(theme.accent),
                    )
            });

        let launcher_open = self.view == View::Launcher;
        let gear = cx.listener(|this, _: &(), _, cx| {
            let view = if this.view == View::Launcher {
                View::Game
            } else {
                View::Launcher
            };
            this.show(view, cx);
        });
        let update = self.updates.available.then(|| {
            let run = cx.listener(|this, _: &(), _, cx| {
                this.install_launcher_update(None, cx);
                cx.notify();
            });
            let label: SharedString = match (&self.updates.state, &self.updates.found) {
                (UpdateState::Idle, Some(found)) => {
                    tf("shell.update.to", &[("version", &found.version)]).into()
                }
                (UpdateState::Idle, None) => t("shell.update.idle").into(),
                (UpdateState::Checking, _) => t("shell.update.checking").into(),
                (UpdateState::Current, _) => t("shell.update.current").into(),
                (UpdateState::Failed, _) => t("shell.update.failed").into(),
            };
            let failure = (self.updates.state == UpdateState::Failed)
                .then(|| SharedString::from(self.updates.failure.clone()));
            button(
                theme,
                "update-launcher",
                label.clone(),
                self.updates.state == UpdateState::Checking,
                move |w, cx| run(&(), w, cx),
            )
            .when_some(failure, tooltip)
            .px(px(12.))
            .py(px(6.))
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border_strong)
            .bg(theme.surface_alt)
            .text_color(theme.accent)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
        });

        let list = div()
            .id("games")
            .role(Role::Navigation)
            .aria_label(t("shell.sidebar.games"))
            .flex()
            .flex_col()
            .size_full()
            .gap(px(4.))
            .p(px(8.))
            .overflow_y_scroll()
            .track_scroll(&self.sidebar_scroll)
            .when(catalog.is_empty(), |d| {
                d.child(
                    div()
                        .m(px(16.))
                        .text_color(theme.muted)
                        .child(if self.loading {
                            t("shell.sidebar.loading")
                        } else {
                            t("shell.sidebar.unavailable")
                        }),
                )
            })
            .children(items);

        div()
            .flex()
            .flex_col()
            .flex_none()
            .h_full()
            .w(px(width))
            .bg(theme.bg)
            .border_r_1()
            .border_color(theme.border)
            .child(
                div()
                    .track_focus(&scroll_focus("sidebar-focus", window, cx))
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .vertical_scrollbar(&self.sidebar_scroll),
            )
            .children(note)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .pl(px(16.))
                    .pr(px(8.))
                    .py(px(8.))
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted)
                            .child(format!("v{LAUNCHER_VERSION}")),
                    )
                    .child({
                        let label = t("shell.sidebar.launcherSettings");
                        let bg = theme.surface_alt;
                        let color = if launcher_open {
                            theme.text
                        } else {
                            theme.muted
                        };
                        let gear =
                            button(theme, "launcher-settings", label, false, move |w, cx| {
                                gear(&(), w, cx)
                            })
                            .aria_selected(launcher_open)
                            .group("launcher-settings")
                            .size(px(32.))
                            .rounded(px(8.))
                            .when(launcher_open, |d| d.bg(bg))
                            .hover(move |s| s.bg(bg))
                            .child(hover_icon(
                                "settings",
                                16.,
                                color,
                                "launcher-settings",
                                theme.text,
                            ));
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .children(update)
                            .child(tooltip(gear, label))
                    }),
            )
            .into_any_element()
    }

    /// A box over the window that takes the clicks, with `card` in its middle.
    fn modal(card: impl IntoElement) -> Stateful<gpui_kit::Div> {
        div()
            .id("backdrop")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::black().opacity(0.6))
            .child(card)
    }

    fn dialog_card(theme: &Theme, title: &'static str) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id("dialog")
            .role(Role::Dialog)
            .aria_label(title)
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(24.))
            .border_1()
            .border_color(theme.border_strong)
            .rounded(px(16.))
            .bg(theme.surface_raised)
            .child(
                div()
                    .text_size(px(22.))
                    .font_weight(FontWeight::BOLD)
                    .child(title),
            )
    }

    /// Asks before a build is deleted, as a system dialog would: Cancel has the focus, Tab stays
    /// between the two buttons and Escape cancels.
    fn confirm_dialog(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let game = self.confirm.as_ref()?.game.clone();
        let [cancel_focus, delete_focus, backdrop_focus] = window
            .use_keyed_state("confirm-focus", cx, |window, cx| {
                let handles = [
                    cx.focus_handle().tab_stop(true).tab_index(0),
                    cx.focus_handle().tab_stop(true).tab_index(0),
                    cx.focus_handle(),
                ];
                window.focus(&handles[0], cx);
                handles
            })
            .read(cx)
            .clone();
        let delete = cx.listener(|this, _: &(), _, cx| {
            this.delete_build(cx);
            cx.notify();
        });
        let cancel = cx.listener(|this, _: &(), _, cx| {
            this.confirm = None;
            cx.notify();
        });
        let escape = cx.listener(|this, e: &KeyDownEvent, _, cx| {
            if e.keystroke.key == "escape" {
                this.confirm = None;
                cx.stop_propagation();
                cx.notify();
            }
        });
        let swap = {
            let (cancel, delete) = (cancel_focus.clone(), delete_focus.clone());
            move |window: &mut Window, cx: &mut App| {
                let next = if cancel.is_focused(window) {
                    &delete
                } else {
                    &cancel
                };
                window.focus(next, cx);
            }
        };
        let swap_back = swap.clone();
        let card = Self::dialog_card(theme, t("shell.library.deleteBuildTitle"))
            .w(px(440.))
            .child(
                div()
                    .text_color(theme.muted)
                    .child(tf("shell.library.deleteBuildConfirm", &[("game", &game)])),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        pill(
                            theme,
                            "confirm-cancel",
                            t("game.home.cancel"),
                            false,
                            false,
                            move |w, cx| cancel(&(), w, cx),
                        )
                        .track_focus(&cancel_focus),
                    )
                    .child(
                        pill(
                            theme,
                            "confirm-delete",
                            t("game.home.deleteBuild"),
                            false,
                            false,
                            move |w, cx| delete(&(), w, cx),
                        )
                        .track_focus(&delete_focus)
                        .bg(theme.primary),
                    ),
            );
        Some(
            Self::modal(card)
                // The window can still be moved and closed.
                .top(px(TITLE_BAR))
                .track_focus(&backdrop_focus)
                .on_action(move |_: &FocusNext, window, cx| swap(window, cx))
                .on_action(move |_: &FocusPrevious, window, cx| swap_back(window, cx))
                .on_key_down(escape)
                .into_any_element(),
        )
    }

    fn diagnostic_dialog(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let preview_focus = scroll_focus("preview-focus", window, cx);
        let diagnostic = self.store.diagnostic.as_ref()?;
        let close = cx.listener(|this, _: &(), _, cx| {
            this.store.diagnostic = None;
            cx.notify();
        });
        let viewport = window.viewport_size();
        let mut card = Self::dialog_card(theme, t("game.diagnostic.title"))
            .w(px(720.))
            .max_w(viewport.width - px(48.))
            .max_h(viewport.height - px(48.));
        let mut buttons = div().flex().flex_none().justify_end().gap(px(8.));
        match &diagnostic.file {
            Ok(file) => {
                let text = file.text.clone();
                let path = file.path.clone();
                let repository = diagnostic.repository.clone();
                card = card
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(t("game.diagnostic.warning")),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted)
                            .child(saved_line(&file.name, &diagnostic.repository)),
                    )
                    .child(
                        div()
                            .track_focus(&preview_focus)
                            .relative()
                            .flex()
                            .flex_col()
                            .min_h(px(120.))
                            .border_1()
                            .border_color(theme.border)
                            .rounded(px(12.))
                            .bg(theme.sunken)
                            .child(
                                div()
                                    .id("preview")
                                    .role(Role::Group)
                                    .aria_label(t("game.diagnostic.content"))
                                    .min_h_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.preview_scroll)
                                    .px(px(16.))
                                    .py(px(12.))
                                    .font_family(assets::MONO)
                                    .text_size(px(11.))
                                    .child(selectable("preview-text", file.text.clone())),
                            )
                            .vertical_scrollbar(&self.preview_scroll),
                    );
                let copy = cx.listener(move |this, _: &(), _, cx| {
                    let result = this.copy(text.clone(), cx);
                    if let Some(d) = &mut this.store.diagnostic {
                        d.copied |= result.is_ok();
                        d.problem = result.err();
                    }
                    cx.notify();
                });
                let folder = cx.listener(move |this, _: &(), _, cx| {
                    let result = this.reveal(std::path::Path::new(&path), cx);
                    if let Some(d) = &mut this.store.diagnostic {
                        d.problem = result.err();
                    }
                    cx.notify();
                });
                let issues = cx.listener(move |this, _: &(), _, cx| {
                    let url = format!("https://github.com/{repository}/issues/new");
                    let result = this.open_link(&url);
                    if let Some(d) = &mut this.store.diagnostic {
                        d.problem = result.err();
                    }
                    cx.notify();
                });
                buttons = buttons
                    .child(
                        pill(
                            theme,
                            "diagnostic-copy",
                            t("game.diagnostic.copy"),
                            false,
                            false,
                            move |w, cx| copy(&(), w, cx),
                        )
                        .bg(theme.primary),
                    )
                    .child(pill(
                        theme,
                        "diagnostic-folder",
                        t("game.diagnostic.openFolder"),
                        false,
                        false,
                        move |w, cx| folder(&(), w, cx),
                    ))
                    .child(pill(
                        theme,
                        "diagnostic-issues",
                        t("game.diagnostic.openIssues"),
                        false,
                        false,
                        move |w, cx| issues(&(), w, cx),
                    ));
            }
            Err(error) => {
                card = card.child(
                    div()
                        .id("diagnostic-error")
                        .role(Role::Alert)
                        .child(error.clone()),
                )
            }
        }
        if let Some(problem) = &diagnostic.problem {
            card = card.child(
                div()
                    .id("diagnostic-problem")
                    .role(Role::Alert)
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .bg(alpha(color(0xc8302c), 0.15))
                    .child(problem.clone()),
            );
        }
        if diagnostic.copied {
            card = card.child(
                div()
                    .id("diagnostic-copied")
                    .role(Role::Status)
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(t("game.diagnostic.copied")),
            );
        }
        buttons = buttons.child(pill(
            theme,
            "diagnostic-close",
            t("game.diagnostic.close"),
            false,
            false,
            move |w, cx| close(&(), w, cx),
        ));
        Some(Self::modal(card.child(buttons)).into_any_element())
    }
}

/// Where the diagnostic file is and whose issues it belongs in: the file's name in the code font,
/// the repository in bold.
fn saved_line(file: &str, repository: &str) -> StyledText {
    let mut rest = t("game.diagnostic.saved");
    let mut text = String::new();
    let (mut file_at, mut repository_at) = (0..0, 0..0);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((name, after)) = after.split_once('}') else {
            break;
        };
        text.push_str(before);
        let start = text.len();
        match name {
            "file" => {
                text.push_str(file);
                file_at = start..text.len();
            }
            _ => {
                text.push_str(repository);
                repository_at = start..text.len();
            }
        }
        rest = after;
    }
    text.push_str(rest);
    let bold = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        ..Default::default()
    };
    StyledText::new(text)
        .with_highlights([(repository_at, bold)])
        .with_font_family_overrides([(file_at, SharedString::from(assets::MONO))])
}
