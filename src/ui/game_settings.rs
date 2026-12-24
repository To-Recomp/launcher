//! A game's settings: the tabs of its manifest, its files, its saves and what it is. The row of
//! one setting is shared with the launcher's own page.

use std::path::Path;

use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{
    div, px, AnyElement, Context, FontWeight, KeyDownEvent, ModifiersChangedEvent, MouseButton,
    MouseDownEvent, Role, ScrollDelta, ScrollEvent, SharedString, Window,
};

use crate::i18n::{t, tf};
use crate::settings::{ActionView, ChoiceStyle, Control, SettingInput, SettingView};

use super::app::{commit_setting, listener, Launcher, Tab, View};
use super::format;
use super::keys::key_name;
use super::model::{Game, Platform};
use super::store::{self, Tone};
use super::theme::{alpha, color, Theme};
use super::widgets::{
    button, dropdown, group, icon, pill, row, section_title, segmented, slider, toggle, Choice,
    DropdownEvent, SliderEvent, SliderState,
};

fn tab_icon(tab: Tab) -> &'static str {
    match tab {
        Tab::Display => "monitor",
        Tab::Graphics => "wand-sparkles",
        Tab::Audio => "volume-2",
        Tab::Controls => "gamepad-2",
        Tab::Saves => "save",
        Tab::Game => "sliders-horizontal",
        Tab::About => "info",
    }
}

fn tab_label(tab: Tab) -> &'static str {
    match tab {
        Tab::Display => t("game.settings.tab.display"),
        Tab::Graphics => t("game.settings.tab.graphics"),
        Tab::Audio => t("game.settings.tab.audio"),
        Tab::Controls => t("game.settings.tab.controls"),
        Tab::Saves => t("game.settings.tab.saves"),
        Tab::Game => t("game.settings.tab.game"),
        Tab::About => t("game.settings.tab.about"),
    }
}

/// How much of the end of a path is always shown: enough for the end of the file name and its
/// extension.
const PATH_END: usize = 22;

/// A path as its start and its end: the end never shrinks and the start is cut with an ellipsis,
/// so the ellipsis falls in the middle.
fn split_path(path: &str) -> (&str, &str) {
    let cut = path
        .char_indices()
        .rev()
        .nth(PATH_END - 1)
        .map_or(0, |(i, _)| i);
    path.split_at(cut)
}

/// A message above the page's cards, with a button that dismisses it.
pub fn error_box(
    theme: &Theme,
    text: String,
    label: &'static str,
    dismiss: impl Fn(&mut Window, &mut gpui_kit::App) + 'static,
) -> AnyElement {
    div()
        .id("error")
        .role(Role::Alert)
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .mt(px(16.))
        .px(px(16.))
        .py(px(12.))
        .border_1()
        .border_color(alpha(color(0xc8302c), 0.6))
        .rounded(px(12.))
        .bg(alpha(color(0xc8302c), 0.15))
        .child(div().min_w_0().child(text))
        .child(
            button(theme, "dismiss-error", label, false, dismiss)
                .text_size(px(18.))
                .text_color(theme.muted)
                .child("×"),
        )
        .into_any_element()
}

/// The box around a text input.
pub fn text_field(theme: &Theme, width: f32) -> gpui_kit::Div {
    div()
        .w(px(width))
        .py(px(2.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.control)
        .text_size(px(13.))
}

pub fn note(theme: &Theme, text: impl Into<SharedString>) -> AnyElement {
    div()
        .mt(px(24.))
        .text_color(theme.muted)
        .child(text.into())
        .into_any_element()
}

/// A row with a value and a button that runs something, then says how it went.
pub struct ActionRow {
    pub id: String,
    pub label: SharedString,
    pub help: Option<SharedString>,
    /// What the action is about (a path, a name), shown before the button.
    pub value: Option<SharedString>,
    pub action: SharedString,
    /// For an action that can't be undone: the first click only asks, with this text.
    pub confirm: Option<SharedString>,
}

impl ActionRow {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<SharedString>,
        action: impl Into<SharedString>,
    ) -> ActionRow {
        ActionRow {
            id: id.into(),
            label: label.into(),
            help: None,
            value: None,
            action: action.into(),
            confirm: None,
        }
    }

    pub fn help(mut self, help: impl Into<SharedString>) -> ActionRow {
        self.help = Some(help.into());
        self
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> ActionRow {
        self.value = Some(value.into());
        self
    }

    pub fn confirm(mut self, confirm: impl Into<SharedString>) -> ActionRow {
        self.confirm = Some(confirm.into());
        self
    }
}

impl Launcher {
    /// `run` starts the work and ends it with [`Launcher::done`] under the row's id.
    pub fn action_row(
        &mut self,
        theme: &Theme,
        first: bool,
        tinted: bool,
        spec: ActionRow,
        cx: &mut Context<Self>,
        run: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui_kit::Div {
        let state = self.actions.get(&spec.id);
        let asking = state.is_some_and(|a| a.asking);
        let busy = state.is_some_and(|a| a.busy);
        let result = state.and_then(|a| a.result.clone());
        let id = spec.id.clone();
        let needs = spec.confirm.is_some();
        let click = cx.listener(move |this, _: &(), window, cx| {
            if this.confirmed(&id, needs) {
                run(this, id.clone(), window, cx);
            }
            cx.notify();
        });
        let text = match (&spec.confirm, asking) {
            (Some(confirm), true) => confirm.clone(),
            _ => spec.action.clone(),
        };
        let control = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .when_some(spec.value, |d, value| {
                d.child(
                    div()
                        .max_w(px(320.))
                        .truncate()
                        .text_size(px(13.))
                        .text_color(theme.muted)
                        .child(value),
                )
            })
            .when_some(result, |d, (message, failed)| {
                d.child(
                    div()
                        .text_size(px(13.))
                        .text_color(if failed { theme.error } else { theme.muted })
                        .child(message),
                )
            })
            .child(pill(
                theme,
                SharedString::from(format!("action-{}", spec.id)),
                text,
                busy,
                tinted,
                move |w, cx| click(&(), w, cx),
            ));
        row(theme, first, spec.label, spec.help, control)
    }

    /// Applies a change to the settings of the page being shown.
    fn change(&mut self, id: String, input: SettingInput, cx: &mut Context<Self>) {
        match self.view {
            View::Launcher => self.apply_launcher_setting(id, input, cx),
            _ => self.apply_setting(id, input, cx),
        }
    }

    pub fn setting_row(
        &mut self,
        theme: &Theme,
        first: bool,
        setting: &SettingView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = setting.id.clone();
        let label: SharedString = setting.label.clone().into();
        let help = setting.help.clone().map(SharedString::from);
        let disabled = !setting.enabled;
        let control: AnyElement = match &setting.control {
            Control::Choices {
                style,
                options,
                value,
                custom,
            } => {
                let choose = |cx: &mut Context<Self>| {
                    let id = id.clone();
                    listener(cx, move |this, index: &usize, _, cx| {
                        this.change(id.clone(), SettingInput::Choice { index: *index }, cx);
                    })
                };
                match style {
                    ChoiceStyle::Toggle => {
                        let set = choose(cx);
                        toggle(
                            theme,
                            SharedString::from(format!("toggle-{id}")),
                            label.clone(),
                            *value == Some(1),
                            disabled,
                            move |on, w, cx| set(&usize::from(on), w, cx),
                        )
                        .into_any_element()
                    }
                    ChoiceStyle::Segmented => {
                        let set = choose(cx);
                        let options: Vec<SharedString> =
                            options.iter().map(|o| o.clone().into()).collect();
                        segmented(
                            theme,
                            &id,
                            &options,
                            *value,
                            disabled,
                            move |index, w, cx| set(&index, w, cx),
                        )
                        .into_any_element()
                    }
                    ChoiceStyle::Dropdown => {
                        let mut choices: Vec<Choice> =
                            options.iter().map(|o| Choice::new(o.clone())).collect();
                        // What the file holds when no choice matches is listed, not chosen.
                        if value.is_none() {
                            choices.push(Choice::new(
                                custom.clone().unwrap_or_else(|| "Custom".to_string()),
                            ));
                        }
                        let current = value.unwrap_or(options.len());
                        let key = format!("setting:{id}");
                        let open = self
                            .open
                            .as_ref()
                            .filter(|(open, _)| *open == key)
                            .map(|(_, at)| *at);
                        let count = options.len();
                        let change = id.clone();
                        let event = cx.listener(move |this, event: &DropdownEvent, _, cx| {
                            match *event {
                                DropdownEvent::Open(at) | DropdownEvent::Highlight(at) => {
                                    this.open = Some((key.clone(), at))
                                }
                                DropdownEvent::Choose(index) => {
                                    this.open = None;
                                    if index < count && index != current {
                                        this.change(
                                            change.clone(),
                                            SettingInput::Choice { index },
                                            cx,
                                        );
                                    }
                                }
                                DropdownEvent::Close => this.open = None,
                            }
                            cx.notify();
                        });
                        dropdown(
                            theme,
                            &id,
                            label.clone(),
                            None,
                            choices,
                            &[],
                            current,
                            open,
                            disabled,
                            window,
                            move |e, w, cx| event(&e, w, cx),
                        )
                        .into_any_element()
                    }
                }
            }
            Control::Slider {
                min,
                max,
                step,
                value,
                format,
            } => {
                let dragged = self
                    .dragging
                    .as_ref()
                    .filter(|(dragged, _)| *dragged == id)
                    .map(|(_, v)| *v);
                let shown = dragged.unwrap_or(*value);
                let change = id.clone();
                let saved = *value;
                let event = cx.listener(move |this, event: &SliderEvent, _, cx| {
                    match *event {
                        SliderEvent::Preview(value) => {
                            this.dragging = Some((change.clone(), value))
                        }
                        SliderEvent::Commit(value) => {
                            this.dragging = None;
                            if value != saved {
                                this.change(change.clone(), SettingInput::Number { value }, cx);
                            }
                        }
                    }
                    cx.notify();
                });
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(slider(
                        theme,
                        &id,
                        label.clone(),
                        SliderState {
                            min: *min,
                            max: *max,
                            step: *step,
                            value: shown,
                        },
                        dragged.is_some(),
                        disabled,
                        move |e, w, cx| event(&e, w, cx),
                    ))
                    .child(
                        div()
                            .min_w(px(32.))
                            .flex()
                            .justify_end()
                            .text_color(theme.muted)
                            .child(format::slider_value(format.as_deref(), shown)),
                    )
                    .into_any_element()
            }
            Control::Text { value } => {
                let state = self.input(
                    &format!("setting:{id}"),
                    value,
                    SharedString::default(),
                    false,
                    Some(commit_setting),
                    window,
                    cx,
                );
                text_field(theme, 216.)
                    .child(
                        Input::new(&state)
                            .appearance(false)
                            .aria_label(label.clone())
                            .disabled(disabled),
                    )
                    .into_any_element()
            }
            Control::Bindings { max, actions } => self
                .key_bindings(theme, &id, *max, actions, disabled, window, cx)
                .into_any_element(),
        };
        row(theme, first, label, help, control)
            .when(disabled, |d| d.opacity(0.45))
            .into_any_element()
    }

    /// Stops listening and binds `name` to the chip that was waiting.
    fn capture(
        &mut self,
        setting: &str,
        action: &str,
        keys: &[String],
        index: usize,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.listening = None;
        let Some(name) = name else {
            cx.notify();
            return;
        };
        let mut next = keys.to_vec();
        match next.get_mut(index) {
            Some(key) => *key = name,
            None => next.push(name),
        }
        let mut unique: Vec<String> = Vec::with_capacity(next.len());
        for key in next {
            if !unique.contains(&key) {
                unique.push(key);
            }
        }
        if unique != keys {
            let input = SettingInput::Bindings {
                action: action.to_string(),
                keys: unique,
            };
            self.change(setting.to_string(), input, cx);
        }
        cx.notify();
    }

    /// The chip that takes the next key, mouse button or wheel step.
    #[allow(clippy::too_many_arguments)]
    fn listening_chip(
        &mut self,
        theme: &Theme,
        setting: &str,
        action: &ActionView,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !self.focus_capture.is_focused(window) {
            self.focus_capture.focus(window, cx);
        }
        type Target = (String, String, Vec<String>, usize);
        let target: Target = (
            setting.to_string(),
            action.key.clone(),
            action.keys.clone(),
            index,
        );
        let bind = |cx: &mut Context<Self>, target: Target| {
            listener(cx, move |this, name: &Option<String>, _, cx| {
                let (setting, action, keys, index) = &target;
                this.capture(setting, action, keys, *index, name.clone(), cx);
            })
        };
        let (key, modifiers, mouse, wheel) = (
            bind(cx, target.clone()),
            bind(cx, target.clone()),
            bind(cx, target.clone()),
            bind(cx, target),
        );
        div()
            .id("listening")
            .role(Role::Button)
            .aria_label(tf("game.keys.pressFor", &[("action", &action.label)]))
            .track_focus(&self.focus_capture)
            .flex_none()
            .px(px(12.))
            .py(px(5.))
            .rounded_full()
            .border_1()
            .border_color(theme.accent)
            .bg(theme.control)
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.accent)
            .child(t("game.keys.press"))
            .on_key_down(move |e: &KeyDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let layout = cx.keyboard_layout().name().to_string();
                key(&key_name(&e.keystroke.key, &layout), window, cx);
            })
            .on_modifiers_changed(move |e: &ModifiersChangedEvent, window, cx| {
                let name = if e.modifiers.shift {
                    "Shift"
                } else if e.modifiers.control {
                    "Ctrl"
                } else if e.modifiers.alt {
                    "Alt"
                } else if e.capslock.on {
                    "Caps Lock"
                } else {
                    return;
                };
                modifiers(&Some(name.to_string()), window, cx);
            })
            .on_any_mouse_down(move |e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.prevent_default();
                let name = match e.button {
                    MouseButton::Left => "Mouse Left",
                    MouseButton::Middle => "Mouse Middle",
                    MouseButton::Right => "Mouse Right",
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Back) => "Mouse 4",
                    MouseButton::Navigate(gpui_kit::NavigationDirection::Forward) => "Mouse 5",
                };
                mouse(&Some(name.to_string()), window, cx);
            })
            .on_scroll(move |e: &ScrollEvent, window, cx| {
                cx.stop_propagation();
                let y = match e.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(p) => p.y,
                };
                if y != 0. {
                    let name = if y > 0. { "Wheel Up" } else { "Wheel Down" };
                    wheel(&Some(name.to_string()), window, cx);
                }
            })
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.listening = None;
                cx.notify();
            }))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn key_bindings(
        &mut self,
        theme: &Theme,
        setting: &str,
        max: usize,
        actions: &[ActionView],
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut list = div().flex().flex_col().gap(px(8.)).min_w(px(320.));
        for action in actions {
            let listening = self
                .listening
                .as_ref()
                .filter(|(a, _)| *a == action.key)
                .map(|(_, i)| *i);
            let listen = |cx: &mut Context<Self>, index: usize| {
                let key = action.key.clone();
                listener(cx, move |this, _: &(), _, cx| {
                    this.listening = Some((key.clone(), index));
                    cx.notify();
                })
            };
            let set = |cx: &mut Context<Self>, keys: Vec<String>| {
                let (setting, action) = (setting.to_string(), action.key.clone());
                listener(cx, move |this, _: &(), _, cx| {
                    let input = SettingInput::Bindings {
                        action: action.clone(),
                        keys: keys.clone(),
                    };
                    this.change(setting.clone(), input, cx);
                })
            };
            let chip = |id: String, label: String| {
                button(theme, SharedString::from(id), label, disabled, |_, _| {})
            };
            let mut chips = div().flex().items_center().gap(px(8.));
            for (index, key) in action.keys.iter().enumerate() {
                if listening == Some(index) {
                    chips =
                        chips.child(self.listening_chip(theme, setting, action, index, window, cx));
                    continue;
                }
                let start = listen(cx, index);
                let rest: Vec<String> = action
                    .keys
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != index)
                    .map(|(_, k)| k.clone())
                    .collect();
                let remove = set(cx, rest);
                chips = chips.child(
                    div()
                        .flex()
                        .child(
                            button(
                                theme,
                                SharedString::from(format!("{setting}-{}-{index}", action.key)),
                                tf(
                                    "game.keys.binding",
                                    &[("action", &action.label), ("key", key)],
                                ),
                                disabled,
                                move |w, cx| start(&(), w, cx),
                            )
                            .px(px(12.))
                            .py(px(5.))
                            .rounded_l(px(999.))
                            .border_1()
                            .border_color(theme.border)
                            .bg(theme.control)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(key.clone()),
                        )
                        .child(
                            button(
                                theme,
                                SharedString::from(format!(
                                    "{setting}-{}-{index}-remove",
                                    action.key
                                )),
                                tf(
                                    "game.keys.remove",
                                    &[("key", key), ("action", &action.label)],
                                ),
                                disabled,
                                move |w, cx| remove(&(), w, cx),
                            )
                            .px(px(8.))
                            .py(px(5.))
                            .rounded_r(px(999.))
                            .border_1()
                            .border_l_0()
                            .border_color(theme.border)
                            .bg(theme.control)
                            .text_size(px(12.))
                            .text_color(theme.muted)
                            .child("×"),
                        ),
                );
            }
            if action.keys.len() < max {
                if listening == Some(action.keys.len()) {
                    chips = chips.child(self.listening_chip(
                        theme,
                        setting,
                        action,
                        action.keys.len(),
                        window,
                        cx,
                    ));
                } else {
                    let start = listen(cx, action.keys.len());
                    chips = chips.child(
                        button(
                            theme,
                            SharedString::from(format!("{setting}-{}-add", action.key)),
                            tf("game.keys.add", &[("action", &action.label)]),
                            disabled,
                            move |w, cx| start(&(), w, cx),
                        )
                        .size(px(28.))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.control)
                        .text_size(px(12.))
                        .child("+"),
                    );
                }
            }
            if action.keys != action.default {
                let reset = set(cx, action.default.clone());
                chips = chips.child(
                    chip(
                        format!("{setting}-{}-reset", action.key),
                        t("game.keys.reset").to_string(),
                    )
                    .on_click(move |_, w, cx| reset(&(), w, cx))
                    .px(px(10.))
                    .py(px(5.))
                    .rounded_full()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.control)
                    .text_size(px(12.))
                    .text_color(theme.accent)
                    .child(t("game.keys.reset")),
                );
            }
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme.muted)
                            .child(action.label.clone()),
                    )
                    .child(chips),
            );
        }
        list
    }

    pub fn game_settings_page(
        &mut self,
        theme: &Theme,
        game: &Game,
        platform: Option<&Platform>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let console = platform.map(|p| p.platform.clone()).unwrap_or_default();
        let location = self.location.clone();
        let view = self.settings.view.clone();
        let has_inputs = self
            .store
            .installation_of(&game.id)
            .is_some_and(|i| i.inputs.iter().any(|i| !i.optional));

        // A tab without any setting is disabled; "Game" also counts the files it shows, "Saves"
        // its backups, and About is always there.
        let enabled = |tab: Tab| {
            tab == Tab::About
                || (tab == Tab::Saves && location.is_some())
                || (tab == Tab::Game && has_inputs)
                || view
                    .as_ref()
                    .is_some_and(|v| v.settings.iter().any(|s| s.tab == tab.id()))
        };
        let mut tab = self.settings.tab.unwrap_or(Tab::Display);
        // Once the settings are known, leave a disabled tab for the first one that has something.
        if view.is_some() && !enabled(tab) {
            tab = Tab::ALL
                .into_iter()
                .find(|t| enabled(*t))
                .unwrap_or(Tab::About);
            self.settings.tab = Some(tab);
        }

        let back = cx.listener(|this, _: &(), _, cx| this.show(View::Game, cx));
        let tabs = Tab::ALL.map(|name| {
            let active = name == tab;
            let choose = cx.listener(move |this, _: &(), _, cx| {
                this.settings.tab = Some(name);
                this.actions.clear();
                this.listening = None;
                cx.notify();
            });
            let (text, muted) = (theme.text, theme.muted);
            button(
                theme,
                SharedString::from(format!("tab-{}", name.id())),
                tab_label(name),
                !enabled(name),
                move |w, cx| choose(&(), w, cx),
            )
            .role(Role::Tab)
            .aria_selected(active)
            .flex_auto()
            .gap(px(8.))
            .px(px(10.))
            .py(px(8.))
            .rounded(px(12.))
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .whitespace_nowrap()
            .font_weight(FontWeight::MEDIUM)
            .text_color(if active { text } else { muted })
            .when(active, |d| {
                d.bg(alpha(theme.accent, 0.18))
                    .border_color(alpha(theme.accent, 0.45))
            })
            .child(icon(tab_icon(name), 18., if active { text } else { muted }))
            .child(tab_label(name))
        });

        let mut page = div()
            .flex()
            .flex_col()
            .p(px(32.))
            .child(
                div().flex().child(
                    button(
                        theme,
                        "back",
                        t("game.settings.back"),
                        false,
                        move |w, cx| back(&(), w, cx),
                    )
                    .gap(px(4.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.muted)
                    .child("‹")
                    .child(t("game.settings.back")),
                ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .mb(px(24.))
                    .text_size(px(40.))
                    .font_weight(FontWeight::BOLD)
                    .child(t("game.settings.title")),
            )
            .child(
                div()
                    .id("tabs")
                    .role(Role::TabList)
                    .flex()
                    .flex_none()
                    .gap(px(2.))
                    .p(px(4.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.tab_bar)
                    .overflow_x_scroll()
                    .children(tabs),
            );

        if let Some(error) = self.settings.action_error.clone() {
            let dismiss = cx.listener(|this, _: &(), _, cx| {
                this.settings.action_error = None;
                cx.notify();
            });
            page = page.child(error_box(
                theme,
                error,
                t("game.settings.dismiss"),
                move |w, cx| dismiss(&(), w, cx),
            ));
        }

        if tab == Tab::Game && has_inputs {
            page = page.child(self.files_section(theme, game, &console, cx));
        }
        if tab == Tab::Saves && location.is_some() {
            page = page.child(self.saves_section(theme, game, cx));
        }

        if tab == Tab::About {
            page = page.child(self.about_section(theme, game, platform, cx));
        } else if location.is_none() {
            page = page.child(note(
                theme,
                tf("game.settings.installFirst", &[("game", &game.name)]),
            ));
        } else if let Some(error) = self.settings.load_error.clone() {
            page = page.child(note(theme, error));
        } else if let Some(view) = view {
            let show_advanced = self.show_advanced(&game.id);
            let in_tab: Vec<&SettingView> =
                view.settings.iter().filter(|s| s.tab == tab.id()).collect();
            let has_advanced = in_tab.iter().any(|s| s.advanced);
            let visible: Vec<&SettingView> = in_tab
                .into_iter()
                .filter(|s| show_advanced || !s.advanced)
                .collect();
            if visible.is_empty() && !(tab == Tab::Game && has_inputs) && tab != Tab::Saves {
                page = page.child(note(theme, t("game.settings.noSettings")));
            }
            // Consecutive settings of the same group share a card under one heading.
            for section in visible.chunk_by(|a, b| a.group == b.group) {
                if let Some(title) = &section[0].group {
                    page = page.child(section_title(theme, title.clone()));
                }
                let mut card = group(theme, theme.group);
                for (i, setting) in section.iter().enumerate() {
                    card = card.child(self.setting_row(theme, i == 0, setting, window, cx));
                }
                page = page.child(card);
            }
            if has_advanced {
                let id = game.id.clone();
                let flip = cx.listener(move |this, _: &(), _, cx| {
                    this.toggle_advanced(&id);
                    cx.notify();
                });
                page = page.child(
                    div().flex().mt(px(24.)).child(
                        pill(
                            theme,
                            "advanced",
                            if show_advanced {
                                t("game.settings.hideAdvanced")
                            } else {
                                t("game.settings.showAdvanced")
                            },
                            false,
                            true,
                            move |w, cx| flip(&(), w, cx),
                        )
                        .px(px(16.))
                        .py(px(8.)),
                    ),
                );
            }
        } else {
            page = page.child(note(theme, t("game.settings.loading")));
        }
        page.into_any_element()
    }

    /// The files the game is built from. Shown even before the game is prepared: it is where the
    /// files are chosen.
    fn files_section(
        &mut self,
        theme: &Theme,
        game: &Game,
        console: &str,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let instance = crate::library::instance_id(console);
        let Some(installation) = self.store.installation_of(&game.id) else {
            return div();
        };
        let used = installation
            .instances
            .iter()
            .find(|i| i.id == instance)
            .map(|i| i.inputs.clone())
            .unwrap_or_default();
        let files: Vec<(String, String, Option<String>)> = installation
            .inputs
            .iter()
            .map(|i| (i.id.clone(), i.label.clone(), used.get(&i.id).cloned()))
            .collect();
        let busy = [
            store::install_job(&game.id),
            store::prepare_job(&game.id, console),
            store::game_job(&game.id, console),
        ]
        .iter()
        .any(|job| self.store.is_running(job));

        let mut card = group(theme, theme.group);
        for (i, (input, label, path)) in files.into_iter().enumerate() {
            let path_text = match &path {
                Some(path) => {
                    let (head, tail) = split_path(path);
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().min_w_0().truncate().child(head.to_string()))
                        .child(div().flex_none().child(tail.to_string()))
                }
                None => div()
                    .flex_1()
                    .italic()
                    .child(t("game.settings.files.notChosen")),
            };
            let (game_id, console) = (game.id.clone(), console.to_string());
            let change = cx.listener(move |this, _: &(), window, cx| {
                this.change_input(&game_id, &console, &input, window, cx);
                cx.notify();
            });
            card = card.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .px(px(16.))
                    .py(px(12.))
                    .min_h(px(55.))
                    .when(i > 0, |d| d.border_t_1().border_color(theme.border))
                    .child(
                        div()
                            // Its own width, up to a share of the row.
                            .max_w(gpui_kit::relative(0.22))
                            .flex_none()
                            .child(label.clone()),
                    )
                    .child(
                        path_text
                            .text_size(px(13.))
                            .text_color(theme.muted)
                            .whitespace_nowrap(),
                    )
                    .child(pill(
                        theme,
                        SharedString::from(format!("change-{i}")),
                        t("game.settings.files.changeButton"),
                        busy,
                        true,
                        move |w, cx| change(&(), w, cx),
                    )),
            );
        }
        let notice = self.store.input_notice.clone().map(|notice| {
            div()
                .mt(px(8.))
                .ml(px(16.))
                .text_size(px(12.))
                .text_color(match notice.tone {
                    Tone::Info => theme.muted,
                    Tone::Success => theme.success,
                    Tone::Error => theme.error,
                })
                .child(notice.text)
        });
        div()
            .flex()
            .flex_col()
            .child(section_title(theme, t("game.settings.files.title")))
            .child(card)
            .children(notice)
    }

    fn saves_section(
        &mut self,
        theme: &Theme,
        game: &Game,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let mut section = div().flex().flex_col();
        let saves = match &self.settings.saves {
            None => return section.child(note(theme, t("game.settings.loading"))),
            Some(Err(error)) => return section.child(note(theme, error.clone())),
            Some(Ok(saves)) => saves.clone(),
        };
        let game_id = game.id.clone();
        let backup = self.action_row(
            theme,
            true,
            true,
            ActionRow::new(
                "saves-backup",
                t("game.saves.backupLabel"),
                t("game.saves.backupButton"),
            )
            .help(t("game.saves.backupHelp")),
            cx,
            move |this, row, window, cx| this.backup_saves(row, &game_id, window, cx),
        );
        let restore = self.action_row(
            theme,
            false,
            true,
            ActionRow::new(
                "saves-restore",
                t("game.saves.restoreLabel"),
                t("game.saves.restoreButton"),
            )
            .help(t("game.saves.restoreHelp")),
            cx,
            |this, row, window, cx| this.restore_saves(row, window, cx),
        );
        section = section
            .child(section_title(theme, t("game.saves.backup")))
            .child(group(theme, theme.group).child(backup).child(restore));

        for (index, folder) in saves.folders.iter().enumerate() {
            let shown = if folder.exists {
                Path::new(&folder.path)
            } else {
                Path::new(&folder.path)
                    .parent()
                    .unwrap_or(Path::new(&folder.path))
            }
            .to_path_buf();
            let location = self.action_row(
                theme,
                true,
                true,
                ActionRow::new(
                    format!("saves-folder-{index}"),
                    t("game.saves.location"),
                    t("game.about.open"),
                )
                .value(folder.path.clone()),
                cx,
                move |this, row, _, cx| {
                    this.reveal(&shown, cx);
                    this.done(&row, Ok(None));
                },
            );
            let mut card = group(theme, theme.group).child(location);
            for file in &folder.files {
                let details = match file.modified {
                    Some(at) => format!("{} · {}", format::size(file.size), format::file_time(at)),
                    None => format::size(file.size),
                };
                let name = file.name.clone();
                card = card.child(
                    self.action_row(
                        theme,
                        false,
                        true,
                        ActionRow::new(
                            format!("save-{index}-{name}"),
                            name.clone(),
                            t("game.saves.delete"),
                        )
                        .value(details)
                        .confirm(t("game.saves.deleteConfirm")),
                        cx,
                        move |this, row, _, cx| this.delete_save(row, index, name.clone(), cx),
                    ),
                );
            }
            section = section
                .child(section_title(theme, t("game.saves.folder")))
                .child(card);
        }
        if saves.folders.iter().all(|f| f.files.is_empty()) {
            section = section.child(note(theme, t("game.saves.none")));
        }
        section
    }

    fn about_section(
        &mut self,
        theme: &Theme,
        game: &Game,
        platform: Option<&Platform>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let muted = |text: String| div().text_color(theme.muted).child(text);
        let tag = self
            .store
            .installation_of(&game.id)
            .map(|i| i.tag.clone())
            .unwrap_or_else(|| t("game.about.notInstalled").to_string());
        let mut card = group(theme, theme.group).mt(px(24.)).child(row(
            theme,
            true,
            t("game.about.game"),
            None,
            muted(game.name.clone()),
        ));
        if let Some(platform) = platform {
            card = card.child(row(
                theme,
                false,
                t("game.about.console"),
                None,
                muted(platform.platform.clone()),
            ));
        }
        card = card.child(row(
            theme,
            false,
            t("game.about.installedRelease"),
            None,
            muted(tag),
        ));
        let url = format!("https://github.com/{}", game.repository);
        card = card.child(self.link_row(
            theme,
            "about-repository",
            t("game.about.repository"),
            game.repository.clone(),
            t("game.about.open"),
            url,
            true,
            cx,
        ));
        card = match self.licenses.get(&game.repository).cloned().flatten() {
            Some(Some(license)) => card.child(self.link_row(
                theme,
                "about-license",
                t("game.about.license"),
                license.name,
                t("game.about.open"),
                license.url,
                true,
                cx,
            )),
            found => card.child(row(
                theme,
                false,
                t("game.about.license"),
                None,
                muted(
                    if found.is_none() {
                        t("game.about.loading")
                    } else {
                        t("game.about.notPublished")
                    }
                    .to_string(),
                ),
            )),
        };
        if let Some(location) = self.location.clone() {
            let folders = [
                (
                    "about-install",
                    t("game.about.installFolder"),
                    Some(location.install_dir),
                ),
                ("about-data", t("game.about.dataFolder"), location.data_dir),
            ];
            for (id, label, path) in folders {
                let Some(path) = path else {
                    continue;
                };
                let target = path.clone();
                card = card.child(self.action_row(
                    theme,
                    false,
                    true,
                    ActionRow::new(id, label, t("game.about.open")).value(path),
                    cx,
                    move |this, row, _, cx| {
                        this.reveal(Path::new(&target), cx);
                        this.done(&row, Ok(None));
                    },
                ));
            }
        }
        let (game, console) = (game.clone(), platform.map(|p| p.platform.clone()));
        card = card.child(
            self.action_row(
                theme,
                false,
                true,
                ActionRow::new(
                    "about-report",
                    t("game.about.wentWrong"),
                    t("game.about.reportBug"),
                )
                .help(t("game.about.reportHelp")),
                cx,
                move |this, row, _, cx| {
                    this.report_game_bug(&game, console.as_deref(), cx);
                    this.done(&row, Ok(None));
                },
            ),
        );
        div().flex().flex_col().child(card)
    }

    /// A row whose button opens a page of github.com.
    #[allow(clippy::too_many_arguments)]
    pub fn link_row(
        &mut self,
        theme: &Theme,
        id: impl Into<String>,
        label: impl Into<SharedString>,
        value: impl Into<SharedString>,
        action: impl Into<SharedString>,
        url: String,
        tinted: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        self.action_row(
            theme,
            false,
            tinted,
            ActionRow::new(id, label, action).value(value),
            cx,
            move |this, row, _, cx| {
                this.open_link(&url, cx);
                this.done(&row, Ok(None));
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::split_path;

    #[test]
    fn a_long_path_keeps_its_end() {
        let (head, tail) = split_path("/very/long/folder/of/discs/Tales é.iso");
        assert_eq!(tail.chars().count(), 22);
        assert_eq!(
            format!("{head}{tail}"),
            "/very/long/folder/of/discs/Tales é.iso"
        );
        assert_eq!(split_path("a.iso"), ("", "a.iso"));
    }
}
