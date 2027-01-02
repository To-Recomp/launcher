//! A game's page: its logo, what can be done with it, how the last action went and its releases.

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::prelude::*;
use gpui_kit::{
    deferred, div, img, px, relative, AnyElement, App, Context, FocusHandle, FontWeight,
    ImageSource, KeyDownEvent, MouseButton, Role, SharedString, Toggled, Window,
};

use crate::catalog::{Maturity, State};
use crate::i18n::{t, tf};
use crate::library::{InstanceState, ReleaseNote};

use super::app::{busy, Launcher, LogKind, View};
use super::assets;
use super::format;
use super::model::{short_name, Game, Platform};
use super::shell::{hover_icon, scroll_focus};
use super::store::{self, TaskState, Tone};
use super::theme::{alpha, color, gradient, mix, Theme};
use super::widgets::{
    button, dropdown, icon, outline, progress, selectable, spinner, tooltip, Choice, DropdownEvent,
};
use super::{FocusNext, FocusPrevious};

/// The letters of every logo stand on the same line: this far from its top to its baseline, and
/// what hangs under it takes the room below, inside `LOGO_BOX`.
const LOGO_BODY: f32 = 76.;
const LOGO_BOX: f32 = 104.;

/// "tos-recomp v1.2", or "v1.2 · Name" when the name doesn't say the tag already.
fn card_title(note: &ReleaseNote) -> String {
    match &note.name {
        Some(name) if !name.is_empty() && *name != note.tag => {
            if name.contains(&note.tag) {
                name.clone()
            } else {
                format!("{} · {name}", note.tag)
            }
        }
        _ => note.tag.clone(),
    }
}

/// What the selector says next to a console: why it can't be played, or how far it is unless it
/// is stable.
fn platform_note(platform: &Platform) -> Option<&'static str> {
    match (platform.state, platform.maturity) {
        (State::Planned, _) => Some(t("game.home.state.planned")),
        (State::InProgress, _) => Some(t("game.home.state.inProgress")),
        (State::Unsupported, _) => Some(t("game.home.state.unsupported")),
        (State::Playable, Some(Maturity::Alpha)) => Some(t("game.home.maturity.alpha")),
        (State::Playable, Some(Maturity::Beta)) => Some(t("game.home.maturity.beta")),
        (State::Playable, _) => None,
    }
}

fn platform_choice(platform: &Platform) -> Choice {
    Choice {
        label: platform.platform.clone().into(),
        prefix: Some(platform.year.to_string().into()),
        note: platform_note(platform).map(Into::into),
        disabled: platform.state != State::Playable,
    }
}

/// What a menu entry does.
type Run = Box<dyn Fn(&mut Window, &mut gpui_kit::App)>;

#[derive(Clone, Copy)]
enum Primary {
    Install,
    Play,
    Prepare,
}

impl Launcher {
    pub fn home_page(
        &mut self,
        theme: &Theme,
        game: &Game,
        platform: Option<&Platform>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let installation = self.store.installation_of(&game.id);
        let installed = installation.is_some();
        let installed_tag = installation.map(|i| i.tag.clone());
        let console = platform.map(|p| p.platform.clone()).unwrap_or_default();
        let state = platform.map_or(InstanceState::NotPrepared, |p| {
            self.store.instance_state(&game.id, &p.platform)
        });
        // Why the selected console can't be installed or prepared, if it can't.
        let unavailable = platform.and_then(|p| match p.state {
            State::Planned => Some(t("game.home.planned")),
            State::InProgress => Some(t("game.home.inProgress")),
            State::Unsupported => Some(t("game.home.unsupported")),
            State::Playable => None,
        });
        let newer = self.store.update_available(&game.id).map(str::to_string);
        let hint: SharedString = match (unavailable, &newer, &installed_tag) {
            (Some(reason), _, _) => reason.into(),
            (None, Some(tag), Some(current)) => tf(
                "game.home.hintUpdate",
                &[("tag", tag), ("current", current)],
            )
            .into(),
            (None, _, None) => t("game.home.hintInstall").into(),
            (None, None, Some(_)) => match state {
                InstanceState::Ready => t("game.home.hintReady"),
                InstanceState::NeedsRebuild => t("game.home.hintRebuild"),
                InstanceState::NotPrepared => t("game.home.hintChoose"),
            }
            .into(),
        };

        let active_job = busy(&self.store, &game.id, &console);
        let is_busy = active_job.is_some();

        div()
            .flex()
            .flex_col()
            .min_h_full()
            .px(px(32.))
            .pt(px(32.))
            .child(self.logo_title(theme, game, window))
            .child(
                div()
                    .mt(px(12.))
                    .mb(px(24.))
                    .text_size(px(16.))
                    .text_color(theme.muted)
                    .child(hint),
            )
            .child(self.home_actions(
                theme,
                game,
                platform,
                state,
                unavailable.is_some(),
                is_busy,
                newer,
                window,
                cx,
            ))
            .child(self.status_card(theme, game, platform, state, installed, cx))
            .children(self.log_box(theme, window, cx))
            // The releases sit at the bottom of the page.
            .child(div().flex_1())
            .child(self.releases(theme, game, cx))
            .into_any_element()
    }

    /// The log, as tall as its text up to a limit. The wheel scrolls the page only once the log
    /// is at its end.
    fn log_box(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let focus = scroll_focus("log-focus", window, cx);
        let Some(log) = self.store.log.clone() else {
            // The next box starts at the top.
            self.log_scroll.set_offset(Default::default());
            return None;
        };
        let scroll = self.log_scroll.clone();
        // Where the log stood before the event: by now the box itself has scrolled.
        let before = scroll.offset().y;
        Some(
            div()
                .track_focus(&focus)
                .on_scroll(move |e, window, cx| {
                    let delta = e.delta.pixel_delta(window.line_height()).y;
                    if (delta > px(0.) && before < px(0.))
                        || (delta < px(0.) && before > -scroll.max_offset().y)
                    {
                        cx.stop_propagation();
                    }
                })
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .mt(px(12.))
                .max_h(px(260.))
                .border_1()
                .border_color(theme.border)
                .rounded(px(12.))
                .bg(theme.sunken)
                .child(
                    div()
                        .id("log")
                        .role(Role::Group)
                        .aria_label(t("game.home.log"))
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.log_scroll)
                        .p(px(16.))
                        .font_family(assets::MONO)
                        .text_size(px(11.))
                        .child(selectable("log-text", log)),
                )
                .vertical_scrollbar(&self.log_scroll)
                .into_any_element(),
        )
    }

    fn logo_title(&mut self, theme: &Theme, game: &Game, window: &Window) -> AnyElement {
        let title = short_name(&game.name).to_string();
        let heading = div()
            .id("title")
            .role(Role::Heading)
            .aria_level(1)
            .aria_label(title.clone())
            .flex_none()
            .mt(px(32.));
        let Some(info) = self.images.info(&game.name) else {
            return heading
                .text_size(px(48.))
                .font_weight(FontWeight::BOLD)
                .text_color(theme.text)
                .child(title)
                .into_any_element();
        };
        let height = LOGO_BODY / info.baseline.max(0.3);
        let scale = window.scale_factor();
        let image = self
            .images
            .logo(&game.name, (height * scale).round() as u32);
        heading
            .min_h(px(LOGO_BOX))
            .children(image.map(|image| {
                img(ImageSource::Render(image))
                    .h(px(height))
                    .w(px(height * info.aspect))
                    .max_w_full()
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn home_actions(
        &mut self,
        theme: &Theme,
        game: &Game,
        platform: Option<&Platform>,
        state: InstanceState,
        unavailable: bool,
        is_busy: bool,
        newer: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The selector keeps the width of the widest label of any game.
        let sizing: Vec<Choice> = self
            .catalog
            .iter()
            .flat_map(|g| g.platforms.iter().map(platform_choice))
            .collect();
        let choices: Vec<Choice> = game.platforms.iter().map(platform_choice).collect();
        let current = platform
            .and_then(|p| game.platforms.iter().position(|q| q == p))
            .unwrap_or(usize::MAX);
        let open = self
            .open
            .as_ref()
            .filter(|(id, _)| id == "platform")
            .map(|(_, active)| *active);
        let names: Vec<String> = game.platforms.iter().map(|p| p.platform.clone()).collect();
        let game_id = game.id.clone();
        let select = cx.listener(move |this, event: &DropdownEvent, _, cx| {
            match *event {
                DropdownEvent::Open(at) | DropdownEvent::Highlight(at) => {
                    this.open = Some(("platform".into(), at))
                }
                DropdownEvent::Choose(at) => {
                    if let Some(name) = names.get(at) {
                        this.choose_platform(&game_id, name.clone());
                    }
                    this.open = None;
                }
                DropdownEvent::Close => this.open = None,
            }
            cx.notify();
        });
        let selector = dropdown(
            theme,
            "platform",
            t("game.home.platform").into(),
            Some(t("game.home.platform").into()),
            choices,
            &sizing,
            current,
            open,
            false,
            window,
            cx,
            move |event, w, cx| select(&event, w, cx),
        );

        let installation = self.store.installation_of(&game.id);
        let required: Vec<&Vec<String>> = installation
            .map(|i| {
                i.inputs
                    .iter()
                    .filter(|i| !i.optional)
                    .map(|i| &i.kinds)
                    .collect()
            })
            .unwrap_or_default();
        let keeps_copy = installation.is_some_and(|i| i.keeps_copy);
        let choose_label = || {
            let chosen = platform.is_some_and(|p| self.store.files_chosen(&game.id, &p.platform));
            match required.as_slice() {
                [] => t("game.home.prepare"),
                _ if chosen => t("game.home.prepare"),
                [kinds] if kinds.len() == 1 && kinds[0] == "folder" => t("game.home.chooseFolder"),
                [_] => t("game.home.chooseFile"),
                _ => t("game.home.chooseFiles"),
            }
        };
        let (label, glyph, primary) = match (installation.is_some(), platform, state) {
            (false, _, _) => (t("game.home.install"), "download", Primary::Install),
            (true, None, _) => (t("game.home.install"), "download", Primary::Install),
            (true, Some(_), InstanceState::Ready) => (t("game.home.play"), "play", Primary::Play),
            (true, Some(_), InstanceState::NeedsRebuild) => (
                if keeps_copy {
                    t("game.home.rebuild")
                } else {
                    t("game.home.prepareAgain")
                },
                "folder",
                Primary::Prepare,
            ),
            (true, Some(_), InstanceState::NotPrepared) => {
                (choose_label(), "folder", Primary::Prepare)
            }
        };
        let unusable = is_busy || platform.is_none() || unavailable;
        let has_menu = installation.is_some() && platform.is_some();
        let has_build =
            has_menu && matches!(state, InstanceState::Ready | InstanceState::NeedsRebuild);
        // The button is as wide as the widest label it may carry, whatever its state.
        let labels = [
            "game.home.install",
            "game.home.play",
            "game.home.rebuild",
            "game.home.prepareAgain",
            "game.home.prepare",
            "game.home.chooseFiles",
            "game.home.chooseFolder",
            "game.home.chooseFile",
        ]
        .map(t);

        let console = platform.map(|p| p.platform.clone()).unwrap_or_default();
        let run = {
            let (game, console) = (game.clone(), console.clone());
            cx.listener(move |this, _: &(), window, cx| {
                match primary {
                    Primary::Install => this.install(&game, cx),
                    Primary::Play => this.play(&game, &console, cx),
                    Primary::Prepare => this.prepare(&game, &console, false, window, cx),
                }
                cx.notify();
            })
        };
        let hover = theme.primary_hover;
        let main = button(theme, "primary", label, unusable, move |w, cx| {
            run(&(), w, cx)
        })
        .h_full()
        .gap(px(8.))
        .px(px(16.))
        .rounded(px(12.))
        .when(has_menu, |d| d.rounded_r(px(0.)))
        .font_weight(FontWeight::SEMIBOLD)
        .when(!unusable, |d| d.hover(move |s| s.bg(hover)))
        .child(icon(glyph, 20., theme.text))
        .child(
            div()
                .flex()
                .flex_col()
                .child(label)
                .children(labels.map(|l| div().h_0().overflow_hidden().child(l))),
        );

        let mut split = div()
            .relative()
            .flex()
            .flex_none()
            .items_stretch()
            .rounded(px(12.))
            .bg(theme.primary)
            .child(main);

        if has_menu {
            let menu_open = self.open.as_ref().is_some_and(|(id, _)| id == "menu");
            let [chevron, settings_focus, delete_focus] = window
                .use_keyed_state("split-focus", cx, |_, cx| {
                    std::array::from_fn::<FocusHandle, 3, _>(|_| {
                        cx.focus_handle().tab_stop(true).tab_index(0)
                    })
                })
                .read(cx)
                .clone();
            // Whether the menu showed when the chevron was pressed: the press itself closes it,
            // as any press outside it does, so the click must not open it again.
            let pressed = window.use_keyed_state("menu-press", cx, |_, _| None::<bool>);
            let toggle = {
                let pressed = pressed.clone();
                cx.listener(move |this, _: &(), _, cx| {
                    let shown = pressed.update(cx, |p, _| p.take()).unwrap_or(menu_open);
                    this.open = (!shown).then(|| ("menu".into(), 0));
                    cx.notify();
                })
            };
            let (press, release) = (pressed.clone(), pressed);
            split = split
                .child(
                    div()
                        .w(px(1.))
                        .my(px(12.))
                        .bg(gpui_kit::white().opacity(0.3)),
                )
                .child(
                    button(
                        theme,
                        "more",
                        t("game.home.moreActions"),
                        false,
                        move |w, cx| toggle(&(), w, cx),
                    )
                    .track_focus(&chevron)
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        press.update(cx, |p, _| *p = Some(menu_open))
                    })
                    .on_mouse_up_out(MouseButton::Left, move |_, _, cx| {
                        release.update(cx, |p, _| *p = None)
                    })
                    .aria_expanded(menu_open)
                    .w(px(40.))
                    .rounded_r(px(12.))
                    .hover(move |s| s.bg(hover))
                    .child(icon("chevron-down", 18., theme.text)),
                );
            if menu_open {
                let settings = cx.listener(|this, _: &(), _, cx| this.show(View::Settings, cx));
                let delete = {
                    let (game, console) = (game.clone(), console.clone());
                    cx.listener(move |this, _: &(), _, cx| {
                        this.open = None;
                        this.ask_delete_build(&game, &console);
                        cx.notify();
                    })
                };
                let away = cx.listener(|this, _: &(), _, cx| {
                    this.open = None;
                    cx.notify();
                });
                // The menu is drawn over the page, which puts it last in the Tab order: Tab
                // goes through it right after the chevron instead.
                let mut items = vec![settings_focus.clone()];
                if has_build && !is_busy {
                    items.push(delete_focus.clone());
                }
                let step = {
                    let chevron = chevron.clone();
                    move |forward: bool, window: &mut Window, cx: &mut App| {
                        let at = items.iter().position(|h| h.is_focused(window));
                        match at {
                            None if forward && chevron.is_focused(window) => {
                                window.focus(&items[0], cx)
                            }
                            None if forward => window.focus_next(cx),
                            None => window.focus_prev(cx),
                            Some(i) if forward && i + 1 < items.len() => {
                                window.focus(&items[i + 1], cx)
                            }
                            Some(_) if forward => {
                                window.focus(&chevron, cx);
                                window.focus_next(cx);
                            }
                            Some(0) => window.focus(&chevron, cx),
                            Some(i) => window.focus(&items[i - 1], cx),
                        }
                    }
                };
                let back = step.clone();
                let escape = cx.listener(move |this, e: &KeyDownEvent, window, cx| {
                    if e.keystroke.key == "escape" {
                        this.open = None;
                        window.focus(&chevron, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
                let accent = theme.accent;
                let item = |id: &'static str,
                            glyph: &'static str,
                            text: &'static str,
                            focus: &FocusHandle,
                            disabled: bool,
                            danger: bool,
                            run: Run| {
                    let tint = if danger && !disabled {
                        color(0xe65a56)
                    } else {
                        theme.text
                    };
                    button(theme, id, text, disabled, run)
                        .when(!disabled, |d| d.track_focus(focus))
                        .role(Role::MenuItem)
                        .group(id)
                        .justify_start()
                        .gap(px(8.))
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .text_size(px(13.))
                        .whitespace_nowrap()
                        .when(!disabled, |d| {
                            d.hover(move |s| s.bg(alpha(accent, 0.16)).text_color(tint))
                        })
                        .child(hover_icon(glyph, 16., theme.text, id, tint))
                        .child(text)
                };
                split = split
                    .on_action(move |_: &FocusNext, window, cx| step(true, window, cx))
                    .on_action(move |_: &FocusPrevious, window, cx| back(false, window, cx))
                    .on_key_down(escape)
                    .child(
                        deferred(
                            div()
                                .id("menu")
                                .role(Role::Menu)
                                .absolute()
                                .top_full()
                                .right_0()
                                .mt(px(6.))
                                .min_w_full()
                                .flex()
                                .flex_col()
                                .p(px(4.))
                                .border_1()
                                .border_color(theme.border_strong)
                                .rounded(px(12.))
                                .bg(theme.menu)
                                .shadow_lg()
                                .occlude()
                                // A press elsewhere closes the menu and still does its job.
                                .on_mouse_down_out(move |_, w, cx| away(&(), w, cx))
                                .child(item(
                                    "menu-settings",
                                    "settings",
                                    t("game.home.settings"),
                                    &settings_focus,
                                    false,
                                    false,
                                    Box::new(move |w, cx| settings(&(), w, cx)),
                                ))
                                .when(has_build, |d| {
                                    d.child(item(
                                        "menu-delete",
                                        "trash",
                                        t("game.home.deleteBuild"),
                                        &delete_focus,
                                        is_busy,
                                        true,
                                        Box::new(move |w, cx| delete(&(), w, cx)),
                                    ))
                                }),
                        )
                        .with_priority(2),
                    );
            }
        }

        let update = newer.map(|tag| {
            let game = game.clone();
            let run = cx.listener(move |this, _: &(), _, cx| {
                this.install(&game, cx);
                cx.notify();
            });
            let accent = theme.accent;
            let title = tf("game.home.updateTo", &[("tag", &tag)]);
            let update = button(theme, "update", title.clone(), is_busy, move |w, cx| {
                run(&(), w, cx)
            })
            .gap(px(8.))
            .px(px(16.))
            .rounded(px(12.))
            .border_1()
            .border_color(alpha(accent, 0.55))
            .bg(alpha(accent, 0.14))
            .hover(move |s| s.bg(alpha(accent, 0.24)))
            .text_color(accent)
            .font_weight(FontWeight::SEMIBOLD)
            .child(icon("download", 18., accent))
            .child(t("game.home.update"));
            tooltip(update, title)
        });

        div()
            .flex()
            .flex_none()
            .gap(px(12.))
            .items_stretch()
            .child(selector)
            .child(split)
            .children(update)
            .into_any_element()
    }

    fn status_card(
        &mut self,
        theme: &Theme,
        game: &Game,
        platform: Option<&Platform>,
        state: InstanceState,
        installed: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let console = platform.map(|p| p.platform.clone()).unwrap_or_default();
        let pending = self
            .store
            .confirmation
            .as_ref()
            .is_some_and(|(id, p)| *id == game.id && *p == console);
        let card = |tint: gpui_kit::Hsla, fill: bool| {
            div()
                .id("status")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(16.))
                .mt(px(24.))
                .px(px(24.))
                .py(px(16.))
                .border_1()
                .border_color(alpha(tint, 0.45))
                .rounded(px(12.))
                .when(fill, |d| d.bg(alpha(tint, 0.12)))
        };
        let body = || div().flex().flex_col().flex_1().min_w_0();
        let detail = |text: String| {
            div()
                .mt(px(2.))
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(selectable("status-text", text))
        };

        if pending {
            let proceed = {
                let (game, console) = (game.clone(), console.clone());
                cx.listener(move |this, _: &(), window, cx| {
                    this.prepare(&game, &console, true, window, cx);
                    cx.notify();
                })
            };
            let decline = cx.listener(|this, _: &(), _, cx| {
                this.store.decline();
                cx.notify();
            });
            return card(theme.warn, true)
                .role(Role::Alert)
                .child(icon("triangle-exclamation-point", 20., theme.warn))
                .child(
                    body()
                        .child(
                            div()
                                .font_weight(FontWeight::BOLD)
                                .child(t("game.home.confirm.title")),
                        )
                        .child(detail(t("game.home.confirm.body").to_string())),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(
                            outline(
                                theme,
                                "proceed",
                                t("game.home.confirm.continue"),
                                move |w, cx| proceed(&(), w, cx),
                            )
                            .bg(theme.warn)
                            .border_color(theme.warn)
                            .text_color(color(0x1a1208))
                            .font_weight(FontWeight::SEMIBOLD),
                        )
                        .child(outline(
                            theme,
                            "decline",
                            t("game.home.cancel"),
                            move |w, cx| decline(&(), w, cx),
                        )),
                )
                .into_any_element();
        }

        let active_job = busy(&self.store, &game.id, &console);
        let active = active_job
            .as_ref()
            .and_then(|job| self.store.progress.get(job));
        // One tint per state: icon, border and background always share it.
        let tone = if active.is_some() {
            Some(Tone::Info)
        } else {
            self.store.status.as_ref().map(|s| s.tone)
        };
        let tint = match tone {
            None => theme.muted,
            Some(Tone::Info) => theme.accent,
            Some(Tone::Success) => theme.success,
            Some(Tone::Error) => theme.error,
        };
        let glyph = match tone {
            Some(Tone::Error) => "triangle-exclamation-point",
            Some(Tone::Success) => "check",
            _ => "info",
        };

        let mut content = body().child(
            div()
                .font_weight(FontWeight::BOLD)
                .child(t("game.home.actionStatus")),
        );
        if let (Some(active), Some(job)) = (active, &active_job) {
            let percent = active
                .fraction
                .map(|f| format!(" · {}%", (f * 100.).round()))
                .unwrap_or_default();
            content = content
                .child(detail(format!("{}{percent}", active.message)))
                .child(progress(
                    theme,
                    "job",
                    active.fraction,
                    t("game.home.progress"),
                ));
            if let Some(tasks) = self.store.tasks.get(job).filter(|t| !t.is_empty()) {
                content = content.child(
                    div()
                        .id("tasks")
                        .role(Role::List)
                        .aria_label(t("game.home.tasks"))
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .mt(px(16.))
                        .pt(px(12.))
                        .border_t_1()
                        .border_color(theme.border)
                        .children(tasks.iter().map(|task| task_row(theme, task))),
                );
            }
        } else {
            let text = match &self.store.status {
                Some(status) => status.text.clone(),
                None => t("game.home.noActions").to_string(),
            };
            content = content.child(detail(text));
        }

        let mut actions = div().flex().flex_none().gap(px(8.));
        if let Some(job) = active_job.clone() {
            if job != store::game_job(&game.id, &console) {
                let cancel = cx.listener(move |this, _: &(), _, cx| {
                    this.cancel(&job);
                    cx.notify();
                });
                actions = actions.child(outline(
                    theme,
                    "cancel",
                    t("game.home.cancel"),
                    move |w, cx| cancel(&(), w, cx),
                ));
            }
        }
        if active_job.is_none()
            && self
                .store
                .failure
                .as_ref()
                .is_some_and(|f| f.game_id == game.id)
        {
            let (game, console) = (game.clone(), platform.map(|p| p.platform.clone()));
            let report = cx.listener(move |this, _: &(), _, cx| {
                this.report_failure(&game, console.as_deref(), cx);
            });
            actions = actions.child(outline(
                theme,
                "diagnose",
                t("game.home.createDiagnostic"),
                move |w, cx| report(&(), w, cx),
            ));
        }
        if platform.is_some()
            && active_job.as_deref() == Some(&store::prepare_job(&game.id, &console))
        {
            let follow = cx.listener(|this, _: &(), _, cx| {
                this.toggle_live_log(cx);
                cx.notify();
            });
            let (text, pressed) = if self.follow_log {
                (t("game.home.hideLiveLog"), Toggled::True)
            } else {
                (t("game.home.liveLog"), Toggled::False)
            };
            actions = actions.child(
                outline(theme, "live-log", text, move |w, cx| follow(&(), w, cx))
                    .aria_toggled(pressed),
            );
        }
        if installed && platform.is_some() && active_job.is_none() {
            let log_button =
                |cx: &mut Context<Self>,
                 id: &'static str,
                 text: &'static str,
                 kind: LogKind,
                 shown: bool| {
                    let (game_id, console) = (game.id.clone(), console.clone());
                    let toggle = cx.listener(move |this, _: &(), _, cx| {
                        this.toggle_log(&game_id, &console, kind, cx);
                        cx.notify();
                    });
                    outline(theme, id, text, move |w, cx| toggle(&(), w, cx))
                        .aria_toggled(if shown { Toggled::True } else { Toggled::False })
                };
            let shown = |kind| self.store.log.is_some() && self.log_kind == kind;
            actions = actions.child(log_button(
                cx,
                "prepare-log",
                t("game.home.prepareLog"),
                LogKind::Prepare,
                shown(LogKind::Prepare),
            ));
            if state == InstanceState::Ready {
                actions = actions.child(log_button(
                    cx,
                    "game-log",
                    t("game.home.gameLog"),
                    LogKind::Game,
                    shown(LogKind::Game),
                ));
            }
        }

        card(tint, tone.is_some())
            .role(Role::Status)
            .child(icon(glyph, 20., tint))
            .child(content)
            .child(actions)
            .into_any_element()
    }

    fn releases(&mut self, theme: &Theme, game: &Game, cx: &mut Context<Self>) -> AnyElement {
        let entry = self
            .releases
            .get(&game.repository)
            .filter(|_| game.has_repository());
        let notes = if game.has_repository() {
            entry.and_then(|e| e.notes.clone())
        } else {
            Some(Default::default()) // nothing is published for a planned game
        };
        let failed = entry.is_some_and(|e| e.failed);
        let section = div().flex().flex_col().flex_none().child(
            div()
                .id("updates-title")
                .role(Role::Heading)
                .aria_level(2)
                .aria_label(t("game.home.latestUpdates"))
                .pt(px(32.))
                .mb(px(16.))
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .child(t("game.home.latestUpdates")),
        );
        let empty = |text: &'static str| div().text_color(theme.muted).child(text);
        let Some(notes) = notes else {
            return section
                .child(empty(if failed {
                    t("game.home.releasesError")
                } else {
                    t("game.home.releasesLoading")
                }))
                .into_any_element();
        };
        if notes.is_empty() {
            return section
                .child(empty(if failed {
                    t("game.home.releasesError")
                } else {
                    t("game.home.releasesNone")
                }))
                .into_any_element();
        }

        let repository = game.repository.clone();
        let cards = notes.iter().enumerate().map(|(i, note)| {
            let featured = i == 0;
            let url = format!(
                "https://github.com/{repository}/releases/tag/{}",
                encode_tag(&note.tag)
            );
            let (entries, more) = format::release_entries(&note.body, 2);
            let date = format::release_date(note.published_at.as_deref());
            let meta = if featured && !date.is_empty() {
                format!("{} · {date}", note.tag)
            } else if featured {
                note.tag.clone()
            } else {
                date
            };
            let title = if featured {
                note.name.clone().unwrap_or_else(|| note.tag.clone())
            } else {
                card_title(note)
            };
            let open = {
                let url = url.clone();
                cx.listener(move |this, _: &(), _, _| {
                    let _ = this.open_link(&url);
                })
            };
            let more_link = (more > 0).then(|| {
                let url = url.clone();
                let open = cx.listener(move |this, _: &(), _, _| {
                    let _ = this.open_link(&url);
                });
                let text = tf("game.home.releaseMore", &[("count", &more.to_string())]);
                button(
                    theme,
                    SharedString::from(format!("release-more-{i}")),
                    text.clone(),
                    false,
                    move |w, cx| open(&(), w, cx),
                )
                .justify_start()
                .text_size(px(12.))
                .text_color(theme.accent.opacity(0.85))
                .hover(|s| s.underline())
                .child(text)
            });
            let mut card = div()
                .relative()
                .flex()
                .flex_col()
                .gap(px(8.))
                .min_w_0()
                .max_h(px(190.))
                .overflow_hidden()
                .px(px(24.))
                .py(px(16.))
                .border_1()
                .border_color(theme.border)
                .rounded(px(16.))
                .bg(theme.card)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(if featured { theme.accent } else { theme.muted })
                        .when(featured, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(meta),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("release-title-{i}")))
                        .role(Role::Heading)
                        .aria_level(3)
                        .aria_label(title.clone())
                        .mt(px(4.))
                        .pr(px(if featured { 28. } else { 0. }))
                        .text_size(px(18.))
                        .font_weight(FontWeight::BOLD)
                        .child(title),
                )
                .when(!entries.is_empty(), |d| {
                    d.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .mt(px(4.))
                            .text_color(theme.muted)
                            .line_height(relative(1.45))
                            .children(entries.into_iter().map(|entry| {
                                div()
                                    .flex()
                                    .child(div().flex_none().w(px(16.)).pl(px(4.)).child("•"))
                                    .child(div().min_w_0().truncate().child(entry))
                            }))
                            .children(more_link),
                    )
                });
            if featured {
                let label = t("game.home.openRelease");
                // Brighter under the pointer.
                let bright = mix(gpui_kit::white(), theme.accent, 0.12);
                let chevron = button(theme, "open-release", label, false, move |w, cx| {
                    open(&(), w, cx)
                })
                .absolute()
                .right(px(16.))
                .top(px(16.))
                .size(px(32.))
                .rounded_full()
                .bg(theme.accent)
                .hover(move |s| s.bg(bright))
                .child(icon("chevron-right", 16., theme.bg));
                card = card
                    .bg(gradient(160., theme.card_top, theme.card_bottom))
                    .border_color(theme.border_strong)
                    .child(tooltip(chevron, label));
            }
            // The newest release's card is wider than the others.
            let mut cell = card.flex_basis(px(0.));
            cell.style().flex_grow = Some(if featured { 1.4 } else { 1. });
            cell
        });
        // Fewer than three releases keep the width of their column.
        let blanks = (notes.len()..3).map(|_| {
            let mut cell = div().flex_basis(px(0.)).min_w_0();
            cell.style().flex_grow = Some(1.);
            cell
        });
        section
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .children(cards.collect::<Vec<_>>())
                    .children(blanks),
            )
            .into_any_element()
    }
}

/// A tag as a segment of a URL.
fn encode_tag(tag: &str) -> String {
    tag.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-._~!*'()".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn task_row(theme: &Theme, task: &store::Task) -> AnyElement {
    let running = task.state == TaskState::Running;
    let state = match task.state {
        TaskState::Running => t("game.home.task.running"),
        TaskState::Ok => t("game.home.task.ok"),
        TaskState::Skipped => t("game.home.task.skipped"),
        TaskState::Failed => t("game.home.task.failed"),
        TaskState::Cancelled => t("game.home.task.cancelled"),
    };
    let circle = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(18.))
        .rounded_full()
        .border_2()
        .border_color(theme.border_strong)
        .text_size(px(10.))
        .line_height(relative(1.))
        .text_color(theme.muted);
    let mark = match task.state {
        TaskState::Running => div()
            .flex_none()
            .child(spinner(&task.id, 18., theme.accent))
            .into_any_element(),
        TaskState::Ok => circle
            .border_color(theme.accent)
            .bg(theme.accent)
            .child(icon("check", 11., theme.sunken))
            .into_any_element(),
        TaskState::Skipped => circle.border_dashed().into_any_element(),
        TaskState::Failed => circle
            .border_color(color(0xc8302c))
            .bg(color(0xc8302c))
            .child(icon("x", 11., gpui_kit::white()))
            .into_any_element(),
        TaskState::Cancelled => circle.child("■").into_any_element(),
    };
    let detail = match task.state {
        TaskState::Running => task.fraction.map(|f| format!("{}%", (f * 100.).round())),
        TaskState::Skipped => Some(state.to_string()),
        _ => task.seconds.map(format::duration),
    };
    let line = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id(SharedString::from(format!("task-mark-{}", task.id)))
                .role(Role::Image)
                .aria_label(state)
                .flex()
                .w(px(20.))
                .flex_none()
                .justify_center()
                .child(mark),
        )
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .flex_1()
                .min_w_0()
                .text_color(if running { theme.text } else { theme.muted })
                .when(running, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(
                    div()
                        .text_size(px(11.))
                        .opacity(0.7)
                        .child(format!("{}/{}", task.index, task.count)),
                )
                .child(task.title.clone()),
        )
        .child(
            div()
                .min_w(px(56.))
                .text_size(px(12.))
                .text_color(if running { theme.text } else { theme.muted })
                .flex()
                .justify_end()
                .children(detail),
        );
    div()
        .id(SharedString::from(format!("task-{}", task.id)))
        .role(Role::ListItem)
        .flex()
        .flex_col()
        .px(px(12.))
        .py(px(9.))
        .rounded(px(12.))
        .text_size(px(13.))
        .when(running, |d| d.bg(alpha(theme.accent, 0.10)))
        .child(line)
        .when(running && !task.text.is_empty(), |d| {
            d.child(
                div()
                    .ml(px(32.))
                    .mt(px(2.))
                    .text_size(px(12.))
                    .text_color(theme.muted)
                    .child(task.text.clone()),
            )
        })
        .when_some(task.fraction.filter(|_| running), |d, fraction| {
            d.child(
                div()
                    .ml(px(32.))
                    .child(progress(theme, &task.id, Some(fraction), &task.title)),
            )
        })
        .into_any_element()
}
