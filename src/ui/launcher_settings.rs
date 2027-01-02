//! The launcher's own settings page.

use std::path::Path;

use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, AnyElement, Context, Focusable, FontWeight, Role, SharedString, Window};

use crate::diagnostics;
use crate::i18n::{self, t, tf};
use crate::net::{Mode, Protocol};
use crate::settings::{Control, SettingView};

use super::app::{relaunch, Launcher, View, LAUNCHER_REPOSITORY, LAUNCHER_VERSION};
use super::format;
use super::game_settings::{error_box, note, text_field, ActionRow};
use super::theme::Theme;
use super::widgets::{group, pill, row, section_title, segmented, selectable, toggle, tooltip};

/// What the launcher is built with; the complete list is `Cargo.lock`.
const CREDITS: [(&str, &str, &str); 7] = [
    (
        "GPUI",
        "Apache-2.0",
        "https://github.com/zed-industries/gpui",
    ),
    (
        "GPUI Component",
        "Apache-2.0",
        "https://github.com/longbridge/gpui-kit",
    ),
    (
        "ureq",
        "MIT or Apache-2.0",
        "https://github.com/algesten/ureq",
    ),
    (
        "toml_edit",
        "MIT or Apache-2.0",
        "https://github.com/toml-rs/toml",
    ),
    ("Inter", "OFL-1.1", "https://github.com/rsms/inter"),
    (
        "JetBrains Mono",
        "OFL-1.1",
        "https://github.com/JetBrains/JetBrainsMono",
    ),
    ("Lucide", "ISC", "https://github.com/lucide-icons/lucide"),
];

/// The launcher's own settings are described in English by a manifest built into the launcher;
/// this shows them in the interface language. What has no message stays as the manifest says it.
/// A note that only concerns Linux (GNOME has no notification area) is added there only.
fn localize(setting: &SettingView, linux: bool) -> SettingView {
    let known = |key: String, fallback: &str| i18n::lookup(&key).unwrap_or(fallback).to_string();
    let mut shown = setting.clone();
    if let Control::Choices { options, .. } = &mut shown.control {
        for option in options {
            *option = known(format!("launcher.option.{option}"), option);
        }
    }
    shown.label = known(
        format!("launcher.setting.{}.label", setting.id),
        &setting.label,
    );
    shown.help = setting.help.as_ref().map(|help| {
        let mut help = known(format!("launcher.setting.{}.help", setting.id), help);
        if setting.id == "minimizeToTray" && linux {
            help.push(' ');
            help.push_str(t("launcher.setting.minimizeToTray.helpLinux"));
        }
        help
    });
    shown.group = setting
        .group
        .as_ref()
        .map(|group| known(format!("launcher.group.{group}"), group));
    shown
}

/// The cards the page always shows: the manifest fills them with its settings and each adds rows
/// of its own. A group the manifest adds later gets a card of its own before About.
const CARDS: [&str; 3] = ["Application", "Updates", "Network"];

impl Launcher {
    fn launcher_rows(
        &mut self,
        theme: &Theme,
        mut card: gpui_kit::Div,
        group_id: &str,
        first: &mut bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let Some(view) = self.page.view.clone() else {
            return card;
        };
        for setting in view
            .settings
            .iter()
            .filter(|s| s.group.as_deref() == Some(group_id))
        {
            let shown = localize(setting, cfg!(target_os = "linux"));
            card = card.child(self.setting_row(theme, *first, &shown, window, cx));
            *first = false;
            // Starting with the system belongs right under the language.
            if setting.id == "language" {
                card = card.children(self.autostart_row(theme, cx));
            }
        }
        card
    }

    fn autostart_row(&mut self, theme: &Theme, cx: &mut Context<Self>) -> Option<gpui_kit::Div> {
        let enabled = self.page.autostart?;
        let set = cx.listener(|this, on: &bool, _, cx| this.set_autostart(*on, cx));
        let label = t("launcher.autostart.label");
        let control = toggle(
            theme,
            "autostart",
            label,
            enabled,
            false,
            move |on, w, cx| set(&on, w, cx),
        );
        let error = self.page.autostart_error.clone().map(|error| {
            div()
                .id("autostart-error")
                .role(Role::Alert)
                .px(px(16.))
                .py(px(8.))
                .text_color(theme.error)
                .child(error)
        });
        Some(
            div()
                .flex()
                .flex_col()
                .child(row(
                    theme,
                    false,
                    label,
                    Some(t("launcher.autostart.help").into()),
                    control,
                ))
                .children(error),
        )
    }

    fn folder_row(&mut self, theme: &Theme, first: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let folders = self.page.folders.as_ref();
        let configured = folders.and_then(|f| f.configured.clone());
        let in_use = folders.map(|f| {
            tf(
                "launcher.folders.inUse",
                &[(
                    "folder",
                    f.in_use
                        .as_deref()
                        .unwrap_or_else(|| t("launcher.folders.inUseNone")),
                )],
            )
        });
        let choose = cx.listener(|this, _: &(), window, cx| this.pick_games_folder(window, cx));
        let reset = cx.listener(|this, _: &(), _, cx| this.set_games_folder(None, cx));
        let control = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .child({
                let value = div()
                    .id("games-folder")
                    .text_size(px(13.))
                    .text_color(theme.muted);
                match configured.clone() {
                    // Selectable text must not be shortened: a long path wraps.
                    Some(path) => tooltip(
                        value
                            .min_w_0()
                            .max_w(px(320.))
                            .child(selectable("games-folder-path", path.clone())),
                        path,
                    ),
                    None => value.flex_none().child(t("launcher.folders.default")),
                }
            })
            .child(pill(
                theme,
                "choose-folder",
                t("launcher.folders.choose"),
                false,
                false,
                move |w, cx| choose(&(), w, cx),
            ))
            .when(configured.is_some(), |d| {
                d.child(pill(
                    theme,
                    "default-folder",
                    t("launcher.folders.useDefault"),
                    false,
                    false,
                    move |w, cx| reset(&(), w, cx),
                ))
            });
        div()
            .flex()
            .flex_col()
            .child(row(
                theme,
                first,
                t("launcher.folders.gamesLabel"),
                Some(t("launcher.folders.gamesHelp").into()),
                control,
            ))
            .when_some(in_use, |d, text| {
                d.child(
                    div()
                        .px(px(16.))
                        .pb(px(12.))
                        .text_size(px(12.))
                        .text_color(theme.muted)
                        .child(selectable("games-folder-in-use", text)),
                )
            })
            .when_some(self.page.folders_error.clone(), |d, error| {
                d.child(
                    div()
                        .id("folders-error")
                        .role(Role::Alert)
                        .px(px(16.))
                        .pb(px(12.))
                        .text_color(theme.error)
                        .child(error),
                )
            })
    }

    fn update_rows(
        &mut self,
        theme: &Theme,
        mut card: gpui_kit::Div,
        first: &mut bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        // Nothing where this installation can't update itself.
        if !self.updates.available {
            return card;
        }
        card = card.child(
            self.action_row(
                theme,
                *first,
                false,
                ActionRow::new(
                    "update-check",
                    t("launcher.updates.version"),
                    t("launcher.updates.checkNow"),
                )
                .value(format!("v{LAUNCHER_VERSION}")),
                cx,
                |this, row, _, cx| this.check_launcher_update(row, cx),
            ),
        );
        *first = false;
        if let Some(version) = self.updates.found.as_ref().map(|u| u.version.clone()) {
            card = card.child(
                self.action_row(
                    theme,
                    false,
                    false,
                    ActionRow::new(
                        "update-install",
                        tf("launcher.updates.available", &[("version", &version)]),
                        t("launcher.updates.install"),
                    )
                    .help(t("launcher.updates.restartHelp")),
                    cx,
                    |this, row, _, cx| this.install_launcher_update(Some(row), cx),
                ),
            );
        }
        card
    }

    fn catalog_row(&mut self, theme: &Theme, first: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let status = self.catalog_status.as_ref();
        // One line: what happened at the last refresh, or that one is under way.
        let described = if self.loading {
            t("launcher.catalog.refreshing").to_string()
        } else {
            match status {
                None => t("launcher.catalog.never").to_string(),
                Some(status) => {
                    let time = format::clock(status.at);
                    let key = if status.error.is_some() {
                        "launcher.catalog.failed"
                    } else if status.updated {
                        "launcher.catalog.updated"
                    } else {
                        "launcher.catalog.upToDate"
                    };
                    tf(key, &[("time", &time)])
                }
            }
        };
        let help: SharedString = match status.and_then(|s| s.error.clone()) {
            Some(error) => error.into(),
            None => t("launcher.catalog.help").into(),
        };
        self.action_row(
            theme,
            first,
            false,
            ActionRow::new(
                "catalog-refresh",
                t("launcher.catalog.label"),
                t("launcher.catalog.refresh"),
            )
            .help(help)
            .value(described),
            cx,
            // The row stays busy until the refresh ends: `load_catalog` ends it.
            |this, _, _, cx| this.load_catalog(cx),
        )
    }

    /// A field of the proxy form, created with `value` when first drawn.
    #[allow(clippy::too_many_arguments)]
    fn proxy_field(
        &mut self,
        theme: &Theme,
        name: &str,
        value: &str,
        placeholder: &str,
        label: &'static str,
        width: f32,
        masked: bool,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = *theme;
        let state = self.input(
            &format!("proxy:{name}"),
            value,
            SharedString::from(placeholder.to_string()),
            masked,
            None,
            window,
            cx,
        );
        let focused = state.read(cx).focus_handle(cx).is_focused(window);
        // The input draws no ring of its own without its appearance: the box does.
        text_field(&theme, width, focused)
            .when(disabled, |d| d.opacity(0.5))
            .child(
                Input::new(&state)
                    .appearance(false)
                    .aria_label(label)
                    .disabled(disabled),
            )
            .into_any_element()
    }

    fn proxy_section(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let section = div()
            .flex()
            .flex_col()
            .child(section_title(theme, t("launcher.proxy.heading")));
        let mut first = true;
        let card = group(theme, theme.surface);
        let mut card = self.launcher_rows(theme, card, "Network", &mut first, window, cx);
        let Some(saved) = self.page.proxy.as_ref() else {
            let section = if first { section } else { section.child(card) };
            return section.when_some(self.page.proxy_notice.clone(), |d, (text, _)| {
                d.child(
                    div()
                        .id("proxy-load-error")
                        .role(Role::Alert)
                        .mt(px(24.))
                        .text_color(theme.error)
                        .child(text),
                )
            });
        };
        let has_password = saved.has_password;
        let password_help: SharedString = match &saved.keychain_error {
            Some(error) => error.clone().into(),
            None => t("launcher.proxy.passwordHelp").into(),
        };
        let draft = self.page.draft.clone();
        let forget = self.page.forget_password;

        let modes = [Mode::System, Mode::None, Mode::Manual];
        let mode_labels: [SharedString; 3] = [
            t("launcher.proxy.mode.system").into(),
            t("launcher.proxy.mode.none").into(),
            t("launcher.proxy.mode.manual").into(),
        ];
        let set_mode = cx.listener(move |this, index: &usize, _, cx| {
            this.set_proxy_mode(modes[*index]);
            cx.notify();
        });
        card = card.child(row(
            theme,
            first,
            t("launcher.proxy.label"),
            Some(t("launcher.proxy.help").into()),
            segmented(
                theme,
                "proxy-mode",
                &mode_labels,
                modes.iter().position(|m| *m == draft.mode),
                false,
                move |index, w, cx| set_mode(&index, w, cx),
            ),
        ));

        if draft.mode == Mode::Manual {
            let protocols = [Protocol::Http, Protocol::Https, Protocol::Socks5];
            let labels: [SharedString; 3] = ["HTTP".into(), "HTTPS".into(), "SOCKS5".into()];
            let set_protocol = cx.listener(move |this, index: &usize, _, cx| {
                this.set_proxy_protocol(protocols[*index]);
                cx.notify();
            });
            card = card.child(row(
                theme,
                false,
                t("launcher.proxy.protocol"),
                None,
                segmented(
                    theme,
                    "proxy-protocol",
                    &labels,
                    protocols.iter().position(|p| *p == draft.protocol),
                    false,
                    move |index, w, cx| set_protocol(&index, w, cx),
                ),
            ));
            let host = self.proxy_field(
                theme,
                "host",
                &draft.host,
                "proxy.example.com",
                t("launcher.proxy.host"),
                216.,
                false,
                false,
                window,
                cx,
            );
            let port = self.proxy_field(
                theme,
                "port",
                &draft.port.to_string(),
                "",
                t("launcher.proxy.port"),
                84.,
                false,
                false,
                window,
                cx,
            );
            card = card.child(row(
                theme,
                false,
                t("launcher.proxy.address"),
                None,
                div().flex().gap(px(8.)).child(host).child(port),
            ));
            let username = self.proxy_field(
                theme,
                "username",
                &draft.username,
                "",
                t("launcher.proxy.username"),
                216.,
                false,
                false,
                window,
                cx,
            );
            card = card.child(row(
                theme,
                false,
                t("launcher.proxy.username"),
                None,
                username,
            ));
            let placeholder = if has_password && !forget {
                t("launcher.proxy.passwordSaved")
            } else {
                ""
            };
            let password = self.proxy_field(
                theme,
                "password",
                "",
                placeholder,
                t("launcher.proxy.password"),
                216.,
                true,
                forget,
                window,
                cx,
            );
            let flip = cx.listener(|this, _: &(), _, cx| {
                this.page.forget_password = !this.page.forget_password;
                cx.notify();
            });
            card = card.child(row(
                theme,
                false,
                t("launcher.proxy.password"),
                Some(password_help),
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(password)
                    .when(has_password, |d| {
                        d.child(pill(
                            theme,
                            "forget-password",
                            if forget {
                                t("launcher.proxy.keepPassword")
                            } else {
                                t("launcher.proxy.forgetPassword")
                            },
                            false,
                            false,
                            move |w, cx| flip(&(), w, cx),
                        ))
                    }),
            ));
            let no_proxy = self.proxy_field(
                theme,
                "noProxy",
                &draft.no_proxy,
                "localhost, .intranet.example",
                t("launcher.proxy.noProxy"),
                216.,
                false,
                false,
                window,
                cx,
            );
            card = card.child(row(
                theme,
                false,
                t("launcher.proxy.noProxy"),
                Some(t("launcher.proxy.noProxyHelp").into()),
                no_proxy,
            ));
        }

        card = card.child(
            self.action_row(
                theme,
                false,
                false,
                ActionRow::new(
                    "proxy-test",
                    t("launcher.proxy.test"),
                    t("launcher.proxy.testAction"),
                )
                .help(t("launcher.proxy.testHelp")),
                cx,
                |this, row, _, cx| this.test_proxy(row, cx),
            ),
        );
        let save = cx.listener(|this, _: &(), _, cx| {
            this.save_proxy(cx);
            cx.notify();
        });
        let notice = self.page.proxy_notice.clone().map(|(text, failed)| {
            div()
                .id("proxy-notice")
                .role(if failed { Role::Alert } else { Role::Status })
                .max_w(px(420.))
                .text_size(px(13.))
                .text_color(if failed { theme.error } else { theme.muted })
                .child(text)
        });
        card = card.child(row(
            theme,
            false,
            t("launcher.proxy.saveLabel"),
            Some(t("launcher.proxy.saveHelp").into()),
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(notice)
                .child(pill(
                    theme,
                    "proxy-save",
                    t("launcher.proxy.save"),
                    false,
                    false,
                    move |w, cx| save(&(), w, cx),
                )),
        ));
        section.child(card)
    }

    fn about_rows(&mut self, theme: &Theme, cx: &mut Context<Self>) -> gpui_kit::Div {
        let muted = |text: String| div().text_color(theme.muted).child(text);
        let mut card = group(theme, theme.surface)
            .child(row(
                theme,
                true,
                t("launcher.about.name"),
                None,
                muted(format!("v{LAUNCHER_VERSION}")),
            ))
            .child(row(
                theme,
                false,
                t("launcher.about.license"),
                None,
                muted("GNU GPL v3".to_string()),
            ));
        card = card.child(self.link_row(
            theme,
            "about-launcher",
            t("launcher.about.repository"),
            LAUNCHER_REPOSITORY,
            t("launcher.about.open"),
            format!("https://github.com/{LAUNCHER_REPOSITORY}"),
            false,
            cx,
        ));
        for (name, license, url) in CREDITS {
            card = card.child(self.link_row(
                theme,
                format!("credit-{name}"),
                tf("launcher.about.builtWith", &[("name", name)]),
                license,
                t("launcher.about.open"),
                url.to_string(),
                false,
                cx,
            ));
        }
        card = card.child(
            self.action_row(
                theme,
                false,
                false,
                ActionRow::new(
                    "report",
                    t("launcher.about.problemLabel"),
                    t("launcher.about.reportBug"),
                )
                .help(t("launcher.about.problemHelp")),
                cx,
                // The row stays busy until the file is built: `report_bug` ends it.
                |this, _, _, cx| this.report_bug(cx),
            ),
        );
        card = card.child(
            self.action_row(
                theme,
                false,
                false,
                ActionRow::new(
                    "diagnostics-folder",
                    t("launcher.diagnostics.folderLabel"),
                    t("launcher.diagnostics.open"),
                )
                .help(t("launcher.diagnostics.folderHelp")),
                cx,
                |this, row, _, cx| {
                    let opened = diagnostics::diagnostics_folder(&this.backend.dirs)
                        .and_then(|folder| this.reveal(Path::new(&folder), cx));
                    this.done(&row, opened.map(|()| None));
                },
            ),
        );
        card = card.child(
            self.action_row(
                theme,
                false,
                false,
                ActionRow::new(
                    "diagnostics-clean",
                    t("launcher.diagnostics.cleanLabel"),
                    t("launcher.diagnostics.clean"),
                )
                .help(t("launcher.diagnostics.cleanHelp"))
                .confirm(t("launcher.diagnostics.confirm")),
                cx,
                |this, row, _, cx| {
                    this.work(
                        cx,
                        |backend| diagnostics::clean(&backend.dirs.log),
                        move |this, cleaned, _| {
                            // A crash file offered by the banner may be gone.
                            this.dismiss_crash();
                            let size = format::size(cleaned.bytes);
                            let text = match cleaned.files {
                                0 => t("launcher.diagnostics.nothing").to_string(),
                                1 => tf("launcher.diagnostics.removedOne", &[("size", &size)]),
                                count => tf(
                                    "launcher.diagnostics.removed",
                                    &[("count", &count.to_string()), ("size", &size)],
                                ),
                            };
                            if this.view == View::Launcher {
                                this.done(&row, Ok(Some(text)));
                            }
                        },
                    );
                },
            ),
        );
        card.child(
            div()
                .px(px(16.))
                .py(px(12.))
                .border_t_1()
                .border_color(theme.border)
                .text_size(px(12.))
                .text_color(theme.muted)
                .child(t("shell.nonAffiliation")),
        )
    }

    pub fn launcher_settings_page(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut page = div().flex().flex_col().p(px(32.)).child(
            div()
                .id("settings-title")
                .role(Role::Heading)
                .aria_label(t("launcher.settings.title"))
                .mt(px(32.))
                .mb(px(24.))
                .text_size(px(40.))
                .font_weight(FontWeight::BOLD)
                .child(t("launcher.settings.title")),
        );

        if self.restart_needed {
            let restart = cx.listener(|this, _: &(), _, cx| {
                this.page.restart_failure = relaunch(cx).err();
                cx.notify();
            });
            let message: SharedString = match &self.page.restart_failure {
                Some(failure) => failure.clone().into(),
                None => t("launcher.restart.message").into(),
            };
            page = page.child(
                div()
                    .id("restart")
                    .role(Role::Status)
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_between()
                    .mt(px(16.))
                    .px(px(16.))
                    .py(px(12.))
                    .border_1()
                    .border_color(theme.border_strong)
                    .rounded(px(12.))
                    .bg(theme.surface_alt)
                    .child(div().min_w_0().child(message))
                    .child(
                        pill(
                            theme,
                            "restart-now",
                            t("launcher.restart.now"),
                            false,
                            false,
                            move |w, cx| restart(&(), w, cx),
                        )
                        .bg(theme.surface_raised),
                    ),
            );
        }
        if let Some(error) = self.page.action_error.clone() {
            let dismiss = cx.listener(|this, _: &(), _, cx| {
                this.page.action_error = None;
                cx.notify();
            });
            page = page.child(error_box(
                theme,
                error,
                t("launcher.settings.dismiss"),
                move |w, cx| dismiss(&(), w, cx),
            ));
        }
        if let Some(error) = self.page.load_error.clone() {
            page = page.child(
                div()
                    .id("load-error")
                    .role(Role::Alert)
                    .child(note(theme, error)),
            );
        } else if self.page.view.is_none() {
            page = page.child(note(theme, t("launcher.settings.loading")));
        }

        let mut first = true;
        let card = group(theme, theme.surface);
        let card = self.launcher_rows(theme, card, "Application", &mut first, window, cx);
        let card = card.child(self.folder_row(theme, first, cx));
        page = page
            .child(section_title(theme, t("launcher.group.Application")))
            .child(card);

        let mut first = true;
        let card = group(theme, theme.surface);
        let card = self.launcher_rows(theme, card, "Updates", &mut first, window, cx);
        let card = self.update_rows(theme, card, &mut first, cx);
        let card = card.child(self.catalog_row(theme, first, cx));
        page = page
            .child(section_title(theme, t("launcher.group.Updates")))
            .child(card);

        page = page.child(self.proxy_section(theme, window, cx));

        let others: Vec<String> = self.page.view.as_ref().map_or_else(Vec::new, |view| {
            let mut groups: Vec<String> = view
                .settings
                .iter()
                .filter_map(|s| s.group.clone())
                .filter(|g| !CARDS.contains(&g.as_str()))
                .collect();
            groups.dedup();
            groups
        });
        for name in others {
            let title = i18n::lookup(&format!("launcher.group.{name}"))
                .map_or_else(|| name.clone(), str::to_string);
            let mut first = true;
            let card = group(theme, theme.surface);
            let card = self.launcher_rows(theme, card, &name, &mut first, window, cx);
            page = page.child(section_title(theme, title)).child(card);
        }

        page.child(section_title(theme, t("launcher.about.heading")))
            .child(self.about_rows(theme, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::localize;
    use crate::settings::{ChoiceStyle, Control, SettingView};

    #[test]
    fn a_manifest_setting_without_a_message_stays_as_the_manifest_says() {
        let setting = SettingView {
            id: "somethingNew".into(),
            label: "Something new".into(),
            help: Some("Help".into()),
            tab: String::new(),
            group: Some("Extras".into()),
            advanced: false,
            enabled: true,
            control: Control::Choices {
                style: ChoiceStyle::Dropdown,
                options: vec!["Nope".into()],
                value: Some(0),
                custom: None,
            },
        };
        assert_eq!(localize(&setting, true), setting);
    }
}
