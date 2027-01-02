//! The notification area icon, which GPUI doesn't provide: a StatusNotifierItem on Linux (its
//! left click shows the launcher, which the appindicator library can't report) and a shell
//! notification icon on Windows.

use futures::channel::mpsc::UnboundedSender;

/// What the player asked for from the icon or its menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Show,
    Quit,
}

/// The menu texts, in the interface language.
#[derive(Debug, Clone)]
pub struct Labels {
    pub show: String,
    pub quit: String,
}

const ICON: &[u8] = include_bytes!("../../assets/app-icons/32x32.png");
const TITLE: &str = "To Recomp Launcher";

/// The icon is shown while this lives.
pub struct Tray(#[allow(dead_code)] imp::Icon);

impl Tray {
    /// Call it on the main thread: Windows delivers the icon's messages to the thread that made it.
    pub fn new(labels: Labels, commands: UnboundedSender<Command>) -> Result<Tray, String> {
        let image = image::load_from_memory(ICON)
            .map_err(|e| format!("Can't read the launcher's icon: {e}"))?
            .into_rgba8();
        imp::Icon::new(labels, image, commands)
            .map(Tray)
            .map_err(|e| format!("Can't put the launcher in the notification area: {e}"))
    }
}

#[cfg(target_os = "linux")]
mod imp {
    use futures::channel::mpsc::UnboundedSender;
    use ksni::blocking::{Handle, TrayMethods};
    use ksni::menu::{MenuItem, StandardItem};

    use super::{Command, Labels, TITLE};

    struct Item {
        labels: Labels,
        icon: ksni::Icon,
        commands: UnboundedSender<Command>,
    }

    impl Item {
        fn send(&self, command: Command) {
            let _ = self.commands.unbounded_send(command);
        }
    }

    impl ksni::Tray for Item {
        fn id(&self) -> String {
            crate::paths::IDENTIFIER.into()
        }

        fn title(&self) -> String {
            TITLE.into()
        }

        fn icon_pixmap(&self) -> Vec<ksni::Icon> {
            vec![self.icon.clone()]
        }

        fn activate(&mut self, _x: i32, _y: i32) {
            self.send(Command::Show);
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            let entry = |label: &str, command: Command| {
                StandardItem {
                    label: label.to_string(),
                    activate: Box::new(move |item: &mut Item| item.send(command)),
                    ..Default::default()
                }
                .into()
            };
            vec![
                entry(&self.labels.show, Command::Show),
                entry(&self.labels.quit, Command::Quit),
            ]
        }
    }

    pub struct Icon(Handle<Item>);

    impl Icon {
        pub fn new(
            labels: Labels,
            image: image::RgbaImage,
            commands: UnboundedSender<Command>,
        ) -> Result<Icon, String> {
            let (width, height) = image.dimensions();
            // The specification wants ARGB in network byte order.
            let data = image
                .pixels()
                .flat_map(|p| [p[3], p[0], p[1], p[2]])
                .collect();
            let item = Item {
                labels,
                icon: ksni::Icon {
                    width: width as i32,
                    height: height as i32,
                    data,
                },
                commands,
            };
            // A panel may start after the launcher (or never, as on GNOME without its
            // extension): the icon appears once one does.
            item.assume_sni_available(true)
                .spawn()
                .map(Icon)
                .map_err(|e| e.to_string())
        }
    }

    impl Drop for Icon {
        fn drop(&mut self) {
            self.0.shutdown().wait();
        }
    }
}

#[cfg(windows)]
mod imp {
    use futures::channel::mpsc::UnboundedSender;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem};
    use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

    use super::{Command, Labels, TITLE};

    pub struct Icon(#[allow(dead_code)] TrayIcon);

    impl Icon {
        pub fn new(
            labels: Labels,
            image: image::RgbaImage,
            commands: UnboundedSender<Command>,
        ) -> Result<Icon, String> {
            let show = MenuItem::with_id("show", &labels.show, true, None);
            let quit = MenuItem::with_id("quit", &labels.quit, true, None);
            let menu = Menu::new();
            menu.append_items(&[&show, &quit])
                .map_err(|e| e.to_string())?;
            let (width, height) = image.dimensions();
            let icon = tray_icon::Icon::from_rgba(image.into_raw(), width, height)
                .map_err(|e| e.to_string())?;

            let clicks = commands.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    let _ = clicks.unbounded_send(Command::Show);
                }
            }));
            MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |event: MenuEvent| {
                let command = match event.id().as_ref() {
                    "show" => Command::Show,
                    "quit" => Command::Quit,
                    _ => return,
                };
                let _ = commands.unbounded_send(command);
            })));
            TrayIconBuilder::new()
                .with_tooltip(TITLE)
                .with_icon(icon)
                .with_menu(Box::new(menu))
                // The menu is the right click's; the left click shows the launcher.
                .with_menu_on_left_click(false)
                .build()
                .map(Icon)
                .map_err(|e| e.to_string())
        }
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use futures::channel::mpsc::UnboundedSender;

    use super::{Command, Labels};

    pub struct Icon;

    impl Icon {
        pub fn new(
            _labels: Labels,
            _image: image::RgbaImage,
            _commands: UnboundedSender<Command>,
        ) -> Result<Icon, String> {
            Err("this system has none the launcher supports".to_string())
        }
    }
}
