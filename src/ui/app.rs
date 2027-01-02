//! The application's state and what it does with it: the views are in the sibling modules.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use futures::channel::{mpsc, oneshot};
use futures::StreamExt;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    px, AnyWindowHandle, App, AsyncApp, ClipboardItem, Context, Entity, FocusHandle, ScrollHandle,
    SharedString, Subscription, Window, WindowBounds,
};

use crate::backend::Backend;
use crate::diagnostics::{self, Created, Kind, Request};
use crate::i18n::{self, t, tf};
use crate::launcher_settings::{self, Folders};
use crate::library::{InputView, ProgressEvent, ReleaseNote, RepositoryLicense};
use crate::net::{self, Mode, Protocol, ProxySettings, ProxyView};
use crate::platform::{autostart, tray};
use crate::settings::saves::{self, SavesView};
use crate::settings::{self, Control, Location, SettingInput, SettingsView};
use crate::updater;

use super::images::Images;
use super::model::{self, Game, Platform};
use super::store::{self, Diagnostic, Status, Store, Tone};

/// The launcher's own repository, where its bug reports go.
pub const LAUNCHER_REPOSITORY: &str = "To-Recomp/launcher";
pub const LAUNCHER_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_TTL: Duration = Duration::from_secs(15 * 60);

/// What the main area shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Game,
    Settings,
    Launcher,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Display,
    Graphics,
    Audio,
    Controls,
    Saves,
    Game,
    About,
}

impl Tab {
    pub const ALL: [Tab; 7] = [
        Tab::Display,
        Tab::Graphics,
        Tab::Audio,
        Tab::Controls,
        Tab::Saves,
        Tab::Game,
        Tab::About,
    ];

    /// The name game manifests use.
    pub fn id(self) -> &'static str {
        match self {
            Tab::Display => "Display",
            Tab::Graphics => "Graphics",
            Tab::Audio => "Audio",
            Tab::Controls => "Controls",
            Tab::Saves => "Saves",
            Tab::Game => "Game",
            Tab::About => "About",
        }
    }
}

/// How the last refresh of the game list went.
pub struct CatalogStatus {
    pub at: DateTime<Local>,
    pub updated: bool,
    pub error: Option<String>,
}

pub struct Releases {
    /// `None` while they load for the first time.
    pub notes: Option<Arc<Vec<ReleaseNote>>>,
    pub failed: bool,
    read_at: Option<Instant>,
    loading: bool,
}

/// The state of a row with a button that runs something.
#[derive(Default)]
pub struct Action {
    /// The first click of an action that can't be undone only asks.
    pub asking: bool,
    pub busy: bool,
    /// The message and whether it is a failure.
    pub result: Option<(String, bool)>,
}

#[derive(Default)]
pub struct GameSettings {
    pub tab: Option<Tab>,
    /// What `view`, `saves` were read for.
    location: Option<Location>,
    pub view: Option<Arc<SettingsView>>,
    pub load_error: Option<String>,
    pub action_error: Option<String>,
    pub saves: Option<Result<Arc<SavesView>, String>>,
    /// The saves tab was the one last drawn: opening it again lists the saves again.
    on_saves: bool,
}

#[derive(Default)]
pub struct LauncherPage {
    opened: bool,
    pub view: Option<Arc<SettingsView>>,
    pub load_error: Option<String>,
    pub action_error: Option<String>,
    pub proxy: Option<ProxyView>,
    pub draft: ProxySettings,
    pub forget_password: bool,
    pub proxy_notice: Option<(String, bool)>,
    pub folders: Option<Folders>,
    pub folders_error: Option<String>,
    pub autostart: Option<bool>,
    pub autostart_error: Option<String>,
    /// Why the launcher could not be started again.
    pub restart_failure: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    Current,
    Failed,
}

pub struct Updates {
    pub available: bool,
    pub found: Option<updater::Update>,
    pub state: UpdateState,
    pub failure: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    Prepare,
    Game,
}

/// A question asked before something is deleted.
pub struct Confirm {
    pub game_id: String,
    pub platform: String,
    pub game: String,
}

/// What the interface remembers between runs.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Preferences {
    last_played: BTreeMap<String, String>,
    show_advanced: BTreeMap<String, bool>,
}

/// A text field. It outlives the window that shows it: closing to the notification area keeps
/// what was typed.
struct Field {
    /// `None` while no window shows it.
    shown: Option<(Entity<InputState>, Subscription)>,
    /// The text, while no window shows it.
    typed: String,
    /// What was last written, or read from where it is kept.
    committed: String,
    /// The value the field was last given; `None` makes it take the next one.
    source: Option<String>,
    placeholder: SharedString,
}

impl Field {
    fn text(&self, cx: &App) -> String {
        match &self.shown {
            Some((state, _)) => state.read(cx).value().to_string(),
            None => self.typed.clone(),
        }
    }
}

/// What may be typed in the field `key`. A value that is already longer than the limit can still
/// be edited.
fn accepts(key: &str, limit: usize, text: &str) -> bool {
    if key == "proxy:port" {
        text.len() <= 5 && text.bytes().all(|b| b.is_ascii_digit())
    } else if key.starts_with("setting:") {
        text.chars().count() <= limit
    } else {
        true
    }
}

/// The longest text a setting's field takes.
const TEXT_LIMIT: usize = 256;

pub struct Launcher {
    pub backend: Arc<Backend>,
    pub store: Store,
    pub images: Images,
    pub catalog: Arc<Vec<Game>>,
    pub loading: bool,
    pub catalog_error: Option<String>,
    pub catalog_status: Option<CatalogStatus>,
    selected: Option<String>,
    pub view: View,
    platform_by_game: HashMap<String, String>,
    preferences: Preferences,
    pub releases: HashMap<String, Releases>,
    /// The repository whose releases were asked for the game's page being shown.
    releases_asked: Option<String>,
    /// Kept only while the About tab is shown.
    pub licenses: HashMap<String, Option<Option<RepositoryLicense>>>,
    /// The open list or menu, by id, with its highlighted entry.
    pub open: Option<(String, usize)>,
    pub actions: HashMap<String, Action>,
    pub settings: GameSettings,
    location_key: Option<(String, String, Option<String>)>,
    pub location: Option<Location>,
    pub page: LauncherPage,
    pub restart_needed: bool,
    pub updates: Updates,
    inputs: HashMap<String, Field>,
    /// The slider being dragged and its value.
    pub dragging: Option<(String, f64)>,
    /// The key-binding chip waiting for a key: action and position.
    pub listening: Option<(String, usize)>,
    pub confirm: Option<Confirm>,
    pub log_kind: LogKind,
    pub follow_log: bool,
    log_follow_id: u64,
    pub main_scroll: ScrollHandle,
    pub sidebar_scroll: ScrollHandle,
    pub log_scroll: ScrollHandle,
    pub preview_scroll: ScrollHandle,
    pub focus: FocusHandle,
    /// Counts the settings changes asked: only the latest one's answer is shown.
    changes: u64,
    pub tray: Option<tray::Tray>,
    tray_commands: mpsc::UnboundedSender<tray::Command>,
    /// The window last opened, the parent of the file dialogs.
    pub window: Option<AnyWindowHandle>,
    /// Where that window was, to open the next one there.
    pub window_bounds: Option<WindowBounds>,
}

/// Runs blocking work on its own thread: installs and preparations take minutes, too long for the
/// executor's shared threads.
fn off_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> oneshot::Receiver<T> {
    let (sender, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = sender.send(work());
    });
    receiver
}

/// An event handler given to an element.
pub type Listener<E> = Box<dyn Fn(&E, &mut Window, &mut App)>;

/// What is told the text of a field once it is written.
pub type Commit = fn(&mut Launcher, &str, String, &mut Context<Launcher>);

/// `cx.listener` as a value that can be returned from a closure.
pub fn listener<E: 'static>(
    cx: &mut Context<Launcher>,
    run: impl Fn(&mut Launcher, &E, &mut Window, &mut Context<Launcher>) + 'static,
) -> Listener<E> {
    Box::new(cx.listener(run))
}

/// Starts the launcher again: the AppImage the player keeps, else this program.
pub fn relaunch(cx: &mut App) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("Can't restart the launcher: {e}");
    let program = match std::env::var_os("APPIMAGE") {
        Some(appimage) => PathBuf::from(appimage),
        None => std::env::current_exe().map_err(fail)?,
    };
    std::process::Command::new(program).spawn().map_err(fail)?;
    cx.quit();
    Ok(())
}

fn input_message(tone: Tone, key: &'static str) -> Status {
    Status::new(tone, t(key))
}

impl Launcher {
    pub fn new(
        backend: Arc<Backend>,
        tray_commands: mpsc::UnboundedSender<tray::Command>,
        cx: &mut Context<Self>,
    ) -> Launcher {
        let preferences = std::fs::read_to_string(backend.dirs.data.join("ui-state.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        let mut launcher = Launcher {
            store: Store::default(),
            images: Images::default(),
            catalog: Arc::default(),
            loading: false,
            catalog_error: None,
            catalog_status: None,
            selected: None,
            view: View::Game,
            platform_by_game: HashMap::new(),
            preferences,
            releases: HashMap::new(),
            releases_asked: None,
            licenses: HashMap::new(),
            open: None,
            actions: HashMap::new(),
            settings: GameSettings::default(),
            location_key: None,
            location: None,
            page: LauncherPage::default(),
            restart_needed: false,
            updates: Updates {
                available: updater::available(),
                found: None,
                state: UpdateState::Idle,
                failure: String::new(),
            },
            inputs: HashMap::new(),
            dragging: None,
            listening: None,
            confirm: None,
            log_kind: LogKind::Prepare,
            follow_log: false,
            log_follow_id: 0,
            main_scroll: ScrollHandle::new(),
            sidebar_scroll: ScrollHandle::new(),
            log_scroll: ScrollHandle::new(),
            preview_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            changes: 0,
            tray: None,
            tray_commands,
            window: None,
            window_bounds: None,
            backend,
        };
        launcher.refresh_library(cx);
        launcher.store.crash = diagnostics::panic::pending(&launcher.backend.dirs.log);
        launcher.load_catalog(cx);
        launcher.check_updates_at_start(cx);
        launcher.sync_tray();
        launcher
    }

    // --- Plumbing -------------------------------------------------------------------------------

    /// Runs `work` off the UI thread, then `then` with its result.
    pub fn work<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Arc<Backend>) -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let backend = self.backend.clone();
        let done = off_thread(move || work(backend));
        cx.spawn(async move |this, cx| {
            if let Ok(result) = done.await {
                let _ = this.update(cx, |this, cx| {
                    then(this, result, cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn save_preferences(&self) {
        let path = self.backend.dirs.data.join("ui-state.json");
        if let Ok(text) = serde_json::to_string_pretty(&self.preferences) {
            // Not remembering is harmless.
            let _ = crate::fs_util::write_atomically(&path, &text);
        }
    }

    // --- Selection ------------------------------------------------------------------------------

    /// The first game until the player picks one (or the picked one left the catalog).
    pub fn game(&self) -> Option<&Game> {
        self.catalog
            .iter()
            .find(|g| Some(&g.id) == self.selected.as_ref())
            .or_else(|| self.catalog.first())
    }

    pub fn platform_of<'a>(&self, game: &'a Game) -> Option<&'a Platform> {
        self.platform_by_game
            .get(&game.id)
            .and_then(|chosen| game.platforms.iter().find(|p| &p.platform == chosen))
            .or_else(|| {
                game.default_platform(
                    self.preferences
                        .last_played
                        .get(&game.id)
                        .map(String::as_str),
                )
            })
    }

    /// The selected game and console.
    pub fn current(&self) -> Option<(Game, Option<Platform>)> {
        let game = self.game()?;
        Some((game.clone(), self.platform_of(game).cloned()))
    }

    fn leave_page(&mut self) {
        self.open = None;
        // The crash banner stays on every page, with what it last said.
        self.actions.retain(|id, _| id == "crash");
        self.listening = None;
        self.dragging = None;
        self.inputs.clear();
    }

    pub fn show(&mut self, view: View, cx: &mut Context<Self>) {
        if self.view != view {
            self.leave_page();
            // The log keeps what it shows, but is no longer re-read.
            self.stop_following();
            // What the last choice of a file said isn't kept for the next visit.
            self.store.input_notice = None;
            self.settings = GameSettings::default();
            self.page = LauncherPage::default();
            self.view = view;
        }
        cx.notify();
    }

    /// Picking a game leaves the launcher's settings and the previous game's.
    pub fn select(&mut self, game_id: &str, cx: &mut Context<Self>) {
        if self.game().is_none_or(|g| g.id != game_id) {
            self.leave_page();
            self.set_log(None);
        }
        self.show(View::Game, cx);
        self.selected = Some(game_id.to_string());
    }

    pub fn choose_platform(&mut self, game_id: &str, platform: String) {
        self.platform_by_game.insert(game_id.to_string(), platform);
    }

    pub fn show_advanced(&self, game_id: &str) -> bool {
        self.preferences
            .show_advanced
            .get(game_id)
            .copied()
            .unwrap_or(false)
    }

    pub fn toggle_advanced(&mut self, game_id: &str) {
        let shown = self.show_advanced(game_id);
        self.preferences
            .show_advanced
            .insert(game_id.to_string(), !shown);
        self.save_preferences();
    }

    /// Loads what the screen being drawn still misses. Idempotent: called on every frame.
    pub fn load_missing(&mut self, cx: &mut Context<Self>) {
        let catalog = self.catalog.clone();
        for game in catalog.iter() {
            if self.store.installation_of(&game.id).is_some() {
                self.check_update(game, cx);
            }
        }
        match self.view {
            View::Launcher => self.open_launcher_page(cx),
            View::Game | View::Settings => {
                let Some((game, platform)) = self.current() else {
                    return;
                };
                // Asked once each time a game's page is shown, not on every frame: a failure is
                // tried again on the next visit.
                let shown = (self.view == View::Game && game.has_repository())
                    .then_some(game.repository.as_str());
                if self.releases_asked.as_deref() != shown {
                    self.releases_asked = shown.map(str::to_string);
                    if let Some(repository) = shown {
                        self.load_releases(repository, cx);
                    }
                }
                self.load_location(&game, platform.as_ref(), cx);
                if self.view == View::Settings {
                    self.load_game_settings(cx);
                }
                if self.view == View::Settings && self.settings.tab == Some(Tab::About) {
                    self.load_license(&game.repository, cx);
                } else {
                    self.licenses.clear();
                }
            }
        }
    }

    // --- Catalog and library --------------------------------------------------------------------

    /// The saved list shows at once; the download then replaces it if something newer exists.
    pub fn load_catalog(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return; // a refresh is already under way
        }
        self.loading = true;
        let cache = self.backend.dirs.data.join("catalog");
        if let Some(saved) = crate::catalog::load_cached(&cache) {
            self.catalog = Arc::new(model::games(&saved));
        }
        let url = std::env::var(crate::catalog::URL_ENV)
            .unwrap_or_else(|_| crate::catalog::DEFAULT_URL.to_string());
        self.work(
            cx,
            move |_| crate::catalog::refresh(&cache, &url),
            |this, result, _| {
                if let Some(catalog) = result.catalog {
                    this.catalog = Arc::new(model::games(&catalog));
                }
                this.catalog_error = result.error.clone();
                this.catalog_status = Some(CatalogStatus {
                    at: Local::now(),
                    updated: result.updated,
                    error: result.error,
                });
                this.loading = false;
                if this.actions.contains_key("catalog-refresh") {
                    this.done("catalog-refresh", Ok(None));
                }
            },
        );
    }

    fn refresh_library(&mut self, cx: &mut Context<Self>) {
        self.work(
            cx,
            |backend| backend.snapshot(),
            |this, snapshot, cx| {
                this.store.installations = snapshot.unwrap_or_default();
                this.location_key = None;
                this.releases_asked = None;
                this.check_builds(cx);
            },
        );
    }

    /// A release with a check command says which of its builds have to be made again.
    fn check_builds(&mut self, cx: &mut Context<Self>) {
        for (game_id, platform, state) in self.store.start_build_checks() {
            let (game, console) = (game_id.clone(), platform.clone());
            self.work(
                cx,
                move |backend| backend.check_instance(&game, &console),
                move |this, checked, cx| {
                    this.store.build_checked(&game_id, &platform);
                    // On an error the state stays what the releases say.
                    if checked.is_ok_and(|instance| instance.state != state) {
                        this.refresh_library(cx);
                    }
                },
            );
        }
    }

    fn load_location(&mut self, game: &Game, platform: Option<&Platform>, cx: &mut Context<Self>) {
        let Some(platform) = platform else {
            self.location = None;
            return;
        };
        let tag = self.store.installation_of(&game.id).map(|i| i.tag.clone());
        let key = (game.id.clone(), platform.platform.clone(), tag);
        if self.location_key.as_ref() == Some(&key) {
            return;
        }
        if self
            .location_key
            .as_ref()
            .is_none_or(|old| old.0 != key.0 || old.1 != key.1)
        {
            self.location = None;
        }
        self.location_key = Some(key.clone());
        let (game_id, console) = (key.0.clone(), key.1.clone());
        self.work(
            cx,
            move |backend| backend.instance_location(&game_id, &console),
            move |this, found, _| {
                if this.location_key.as_ref() == Some(&key) {
                    this.location = found.ok().flatten();
                }
            },
        );
    }

    fn load_releases(&mut self, repository: &str, cx: &mut Context<Self>) {
        let entry = self
            .releases
            .entry(repository.to_string())
            .or_insert(Releases {
                notes: None,
                failed: false,
                read_at: None,
                loading: false,
            });
        if entry.loading || entry.read_at.is_some_and(|at| at.elapsed() < RELEASES_TTL) {
            return;
        }
        entry.loading = true;
        if entry.failed {
            // Loading again, rather than still failed.
            entry.failed = false;
            entry.notes = None;
        }
        let repository = repository.to_string();
        let asked = repository.clone();
        self.work(
            cx,
            move |backend| backend.game_releases(&asked),
            move |this, result, _| {
                if let Some(entry) = this.releases.get_mut(&repository) {
                    entry.loading = false;
                    // Only an answer is kept for a while; notes read earlier stay on a failure.
                    match result {
                        Ok(notes) => {
                            entry.notes = Some(Arc::new(notes));
                            entry.read_at = Some(Instant::now());
                        }
                        Err(_) if entry.notes.is_none() => {
                            entry.notes = Some(Arc::default());
                            entry.failed = true;
                        }
                        Err(_) => {}
                    }
                }
            },
        );
    }

    fn load_license(&mut self, repository: &str, cx: &mut Context<Self>) {
        if self.licenses.contains_key(repository) {
            return;
        }
        self.licenses.insert(repository.to_string(), None);
        let repository = repository.to_string();
        let asked = repository.clone();
        self.work(
            cx,
            move |backend| backend.game_license(&asked),
            move |this, license, _| {
                if let Some(entry) = this.licenses.get_mut(&repository) {
                    *entry = Some(license.ok().flatten());
                }
            },
        );
    }

    fn check_update(&mut self, game: &Game, cx: &mut Context<Self>) {
        if !self.store.start_update_check(&game.id, Instant::now()) {
            return;
        }
        let (id, repository) = (game.id.clone(), game.repository.clone());
        self.work(
            cx,
            move |backend| backend.latest_release_tag(&repository),
            move |this, newest, _| this.store.update_checked(&id, newest, Instant::now()),
        );
    }

    // --- Jobs -----------------------------------------------------------------------------------

    pub fn cancel(&mut self, job: &str) {
        self.backend.jobs.cancel(job);
    }

    /// Runs a job that reports progress: its events and its result arrive in order.
    fn run_job<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        work: impl FnOnce(Arc<Backend>, &mut dyn FnMut(ProgressEvent)) -> T + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        enum Message<T> {
            Progress(ProgressEvent),
            Done(T),
        }
        let (sender, mut receiver) = mpsc::unbounded();
        let backend = self.backend.clone();
        std::thread::spawn(move || {
            let result = work(backend, &mut |event| {
                let _ = sender.unbounded_send(Message::Progress(event));
            });
            let _ = sender.unbounded_send(Message::Done(result));
        });
        cx.spawn(async move |this, cx| {
            while let Some(message) = receiver.next().await {
                match message {
                    Message::Progress(event) => {
                        let _ = this.update(cx, |this, cx| {
                            this.store.apply_progress(event);
                            cx.notify();
                        });
                    }
                    Message::Done(result) => {
                        let _ = this.update(cx, |this, cx| {
                            then(this, result, cx);
                            this.refresh_library(cx);
                            cx.notify();
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn set_log(&mut self, log: Option<String>) {
        self.store.log = log;
        self.stop_following();
    }

    /// Stops re-reading the log and drops what is still being read.
    fn stop_following(&mut self) {
        self.follow_log = false;
        self.log_follow_id += 1;
    }

    pub fn install(&mut self, game: &Game, cx: &mut Context<Self>) {
        let job = store::install_job(&game.id);
        self.set_log(None);
        self.store
            .begin(&job, t("shell.library.lookingForRelease").to_string());
        let (id, repository, name) = (game.id.clone(), game.repository.clone(), game.name.clone());
        let installing = id.clone();
        self.run_job(
            cx,
            move |backend, emit| backend.install_game(&installing, &repository, emit),
            move |this, result, _| {
                let result = result.map(|installation| {
                    tf(
                        "shell.library.installed",
                        &[("game", &name), ("tag", &installation.tag)],
                    )
                });
                this.store.finish(&job, &id, None, result);
            },
        );
    }

    /// Prepares a console from the player's files. It uses the files the instance already has
    /// (kept from an earlier build, or chosen in the game's settings) and asks only for the ones
    /// it hasn't: those with no path saved, and the ones the preparation then finds gone. A
    /// rebuild first tries without asking for anything.
    pub fn prepare(
        &mut self,
        game: &Game,
        platform: &str,
        acknowledged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(installation) = self.store.installation_of(&game.id) else {
            return;
        };
        let id = crate::library::instance_id(platform);
        let saved = installation
            .instances
            .iter()
            .find(|i| i.id == id)
            .map(|i| i.inputs.clone())
            .unwrap_or_default();
        let rebuild = self.store.instance_state(&game.id, platform)
            == crate::library::InstanceState::NeedsRebuild;
        let missing: Vec<InputView> = installation
            .inputs
            .iter()
            .filter(|i| !rebuild && !i.optional && !saved.contains_key(&i.id))
            .map(clone_input)
            .collect();
        let (game, platform) = (game.clone(), platform.to_string());
        self.window = Some(window.window_handle());
        // Not tied to the window: it goes on when the launcher is closed to the notification
        // area.
        cx.spawn(async move |this, cx| {
            let mut inputs = BTreeMap::new();
            for input in missing {
                match Self::pick_input(&this, &input, cx).await {
                    Some(path) => inputs.insert(input.id, path),
                    None => return,
                };
            }
            let _ = this.update(cx, |this, cx| {
                this.run_preparation(game, platform, inputs, acknowledged, cx)
            });
        })
        .detach();
    }

    fn run_preparation(
        &mut self,
        game: Game,
        platform: String,
        inputs: BTreeMap<String, PathBuf>,
        acknowledged: bool,
        cx: &mut Context<Self>,
    ) {
        let job = store::prepare_job(&game.id, &platform);
        let label = self
            .store
            .installation_of(&game.id)
            .and_then(|i| i.prepare_label.clone())
            .unwrap_or_else(|| t("shell.library.preparing").to_string());
        self.set_log(None);
        self.store.begin(&job, label);
        cx.notify();

        let (game_id, console, chosen) = (game.id.clone(), platform.clone(), inputs.clone());
        let (sender, receiver) = oneshot::channel();
        self.run_job(
            cx,
            move |backend, emit| {
                backend.prepare_instance(&game_id, &console, chosen, acknowledged, emit)
            },
            move |_, result, _| {
                let _ = sender.send(result);
            },
        );
        cx.spawn(async move |this, cx| {
            let Ok(result) = receiver.await else {
                return;
            };
            // A file that is gone is only found out by the preparation, which names it: ask for
            // that one and go on.
            let missing = result
                .as_ref()
                .err()
                .and_then(|e| e.strip_prefix("Missing file: "))
                .and_then(|rest| rest.strip_suffix('.'))
                .map(str::to_string);
            let input = this
                .update(cx, |this, cx| {
                    let text = result.map(|_| tf("shell.library.ready", &[("game", &game.name)]));
                    this.store.finish(&job, &game.id, Some(&platform), text);
                    cx.notify();
                    this.store
                        .installation_of(&game.id)?
                        .inputs
                        .iter()
                        .find(|i| Some(&i.label) == missing.as_ref() && !inputs.contains_key(&i.id))
                        .map(clone_input)
                })
                .ok()
                .flatten();
            let Some(input) = input else {
                return;
            };
            let Some(path) = Self::pick_input(&this, &input, cx).await else {
                return;
            };
            let mut inputs = inputs;
            inputs.insert(input.id, path);
            let _ = this.update(cx, |this, cx| {
                this.run_preparation(game, platform, inputs, acknowledged, cx)
            });
        })
        .detach();
    }

    /// Asks the player for one input; `None` when they close the dialog, which is then said.
    async fn pick_input(
        this: &gpui_kit::WeakEntity<Self>,
        input: &InputView,
        cx: &mut AsyncApp,
    ) -> Option<PathBuf> {
        let picked = Self::ask_input(this, input, cx).await;
        if picked.is_none() {
            let _ = this.update(cx, |this, cx| {
                this.store.status = Some(input_message(Tone::Info, "shell.library.nothingChanged"));
                cx.notify();
            });
        }
        picked
    }

    /// The dialog belongs to the launcher's window, when there is one.
    async fn ask_input(
        this: &gpui_kit::WeakEntity<Self>,
        input: &InputView,
        cx: &mut AsyncApp,
    ) -> Option<PathBuf> {
        let folder = input.kinds.len() == 1 && input.kinds[0] == "folder";
        let window = this.update(cx, |this, _| this.window).ok()?;
        let plain = || {
            let dialog = rfd::AsyncFileDialog::new().set_title(&input.label);
            if !folder && !input.extensions.is_empty() {
                dialog.add_filter(&input.label, &input.extensions)
            } else {
                dialog
            }
        };
        let dialog = window
            .and_then(|handle| {
                handle
                    .update(cx, |_, window, _| plain().set_parent(window))
                    .ok()
            })
            .unwrap_or_else(plain);
        let picked = if folder {
            dialog.pick_folder().await
        } else {
            dialog.pick_file().await
        };
        picked.map(|file| file.path().to_path_buf())
    }

    /// Chooses another file for one input. Nothing is built: the choice is kept, and the game
    /// then offers a rebuild that uses it. The same file as the one in use changes nothing.
    pub fn change_input(
        &mut self,
        game_id: &str,
        platform: &str,
        input_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(installation) = self.store.installation_of(game_id) else {
            return;
        };
        let Some(input) = installation
            .inputs
            .iter()
            .find(|i| i.id == input_id)
            .map(clone_input)
        else {
            return;
        };
        let id = crate::library::instance_id(platform);
        let before = installation
            .instances
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.inputs.get(input_id))
            .cloned();
        self.store.input_notice = None;
        let (game_id, platform) = (game_id.to_string(), platform.to_string());
        self.window = Some(window.window_handle());
        cx.spawn(async move |this, cx| {
            let Some(path) = Self::ask_input(&this, &input, cx).await else {
                return; // the dialog was closed: nothing to say
            };
            let _ = this.update(cx, |this, cx| {
                let picked = path.to_string_lossy().into_owned();
                if before.as_deref() == Some(picked.as_str()) {
                    if this.shows_settings_of(&game_id) {
                        this.store.input_notice =
                            Some(input_message(Tone::Info, "shell.library.sameFile"));
                    }
                    cx.notify();
                    return;
                }
                let input_id = input.id.clone();
                let chosen_for = game_id.clone();
                this.work(
                    cx,
                    move |backend| backend.set_instance_input(&game_id, &platform, &input.id, path),
                    move |this, result, cx| {
                        if this.shows_settings_of(&chosen_for) {
                            this.store.input_notice = Some(match result {
                                // The backend also knows the same file reached by another path:
                                // it kept the one it had.
                                Ok(view) if view.inputs.get(&input_id) == Some(&picked) => {
                                    input_message(Tone::Success, "shell.library.fileKept")
                                }
                                Ok(_) => input_message(Tone::Info, "shell.library.sameFile"),
                                Err(e) => Status::new(Tone::Error, e),
                            });
                        }
                        this.refresh_library(cx);
                    },
                );
            });
        })
        .detach();
    }

    fn shows_settings_of(&self, game_id: &str) -> bool {
        self.view == View::Settings && self.game().is_some_and(|g| g.id == game_id)
    }

    pub fn play(&mut self, game: &Game, platform: &str, cx: &mut Context<Self>) {
        let job = store::game_job(&game.id, platform);
        self.store.starting(&game.id, platform, &game.name);
        let (exit, exited) = oneshot::channel();
        let (id, console) = (game.id.clone(), platform.to_string());
        let (game_id, chosen) = (id.clone(), console.clone());
        self.work(
            cx,
            move |backend| {
                backend.start_game(&game_id, &chosen, move |code| {
                    let _ = exit.send(code);
                })
            },
            move |this, started, cx| match started {
                Ok(()) => {
                    this.preferences.last_played.insert(id, console);
                    this.save_preferences();
                    // The game runs on its own: the launcher only has to stay for what it
                    // reports afterwards.
                    if launcher_settings::behavior(&this.backend.dirs.config)
                        .is_ok_and(|b| b.close_on_launch)
                    {
                        cx.quit();
                    }
                }
                Err(error) => this.store.start_failed(&id, &console, error),
            },
        );
        cx.spawn(async move |this, cx| {
            if let Ok(code) = exited.await {
                let _ = this.update(cx, |this, cx| {
                    this.store.game_exited(&job, code);
                    this.refresh_library(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Quick play from the sidebar: starts the console the game was last played on (else its most
    /// recent ready one).
    pub fn quick_play(&mut self, game_id: &str, cx: &mut Context<Self>) {
        let catalog = self.catalog.clone();
        let Some(game) = catalog.iter().find(|g| g.id == game_id) else {
            return;
        };
        let last = self.preferences.last_played.get(game_id).cloned();
        let ready = |p: &Platform| {
            self.store.instance_state(game_id, &p.platform) == crate::library::InstanceState::Ready
        };
        let Some(platform) = game
            .quick_play(ready, last.as_deref())
            .map(|p| p.platform.clone())
        else {
            return;
        };
        if self.store.is_running(&store::game_job(game_id, &platform)) {
            return;
        }
        self.select(game_id, cx); // the game's page shows how it went
        self.choose_platform(game_id, platform.clone());
        self.play(game, &platform, cx);
    }

    pub fn ask_delete_build(&mut self, game: &Game, platform: &str) {
        self.confirm = Some(Confirm {
            game_id: game.id.clone(),
            platform: platform.to_string(),
            game: game.name.clone(),
        });
    }

    /// Deletes the build of a console after the player confirmed; the saves are kept.
    pub fn delete_build(&mut self, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        self.set_log(None);
        self.store.failure = None;
        self.work(
            cx,
            move |backend| backend.delete_build(&confirm.game_id, &confirm.platform),
            move |this, result, cx| {
                this.store.status = Some(match result {
                    Ok(()) => Status::new(
                        Tone::Success,
                        tf("shell.library.buildDeleted", &[("game", &confirm.game)]),
                    ),
                    Err(e) => Status::new(Tone::Error, e),
                });
                this.refresh_library(cx);
            },
        );
    }

    // --- Logs -----------------------------------------------------------------------------------

    fn read_log(&mut self, game_id: &str, platform: &str, kind: LogKind, cx: &mut Context<Self>) {
        let (game_id, platform) = (game_id.to_string(), platform.to_string());
        let id = self.log_follow_id;
        self.work(
            cx,
            move |backend| {
                let name = match kind {
                    LogKind::Prepare => "prepare",
                    LogKind::Game => "game",
                };
                backend.read_instance_log(&game_id, &platform, name)
            },
            move |this, log, _| {
                if this.log_follow_id != id {
                    return; // closed or replaced while it was read
                }
                // Kept scrolled to the end unless the player scrolled up to read.
                let scroll = &this.log_scroll;
                let pinned =
                    this.store.log.is_none() || scroll.max_offset().y + scroll.offset().y < px(24.);
                this.store.log = Some(match log {
                    Ok(text) if text.is_empty() => t("shell.library.logEmpty").to_string(),
                    Ok(text) => text,
                    Err(e) => e,
                });
                if pinned && this.follow_log {
                    scroll.scroll_to_bottom();
                }
            },
        );
    }

    pub fn toggle_log(
        &mut self,
        game_id: &str,
        platform: &str,
        kind: LogKind,
        cx: &mut Context<Self>,
    ) {
        if self.store.log.is_some() && self.log_kind == kind {
            self.set_log(None);
            return;
        }
        // The other log takes the box's place once read; a newly shown one starts at the top.
        self.stop_following();
        self.log_kind = kind;
        self.log_scroll.set_offset(Default::default());
        self.read_log(game_id, platform, kind, cx);
    }

    /// The preparation's log, re-read every second while it runs; once it ended, read a last time.
    /// What is followed is the console being shown: once it isn't preparing (the preparation
    /// ended, or another console was picked), its log is read a last time.
    pub fn toggle_live_log(&mut self, cx: &mut Context<Self>) {
        if self.follow_log {
            self.set_log(None);
            return;
        }
        self.set_log(None);
        self.log_kind = LogKind::Prepare;
        self.follow_log = true;
        let id = self.log_follow_id;
        cx.spawn(async move |this, cx| loop {
            let go_on = this.update(cx, |this, cx| {
                if this.log_follow_id != id {
                    return false;
                }
                let Some((game, Some(platform))) = this.current() else {
                    this.follow_log = false;
                    return false;
                };
                let running = this
                    .store
                    .is_running(&store::prepare_job(&game.id, &platform.platform));
                this.read_log(&game.id, &platform.platform, LogKind::Prepare, cx);
                if !running {
                    this.follow_log = false;
                }
                running
            });
            if !matches!(go_on, Ok(true)) {
                break;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        })
        .detach();
    }

    // --- Diagnostics ----------------------------------------------------------------------------

    fn report(&mut self, repository: String, request: Request, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |backend| diagnostics::build_report(&backend.dirs, &backend.root, request),
            move |this, file, _| {
                this.show_diagnostic(repository, file);
                // The "Report a bug" rows are busy until the file is there.
                for row in ["report", "about-report"] {
                    if let Some(action) = this.actions.get_mut(row) {
                        action.busy = false;
                    }
                }
            },
        );
    }

    fn show_diagnostic(&mut self, repository: String, file: Result<Created, String>) {
        self.preview_scroll.set_offset(Default::default());
        self.store.diagnostic = Some(Diagnostic {
            repository,
            file,
            copied: false,
            problem: None,
        });
    }

    /// The diagnostic file of the last failure of `game`, shown for review.
    pub fn report_failure(&mut self, game: &Game, current: Option<&str>, cx: &mut Context<Self>) {
        let Some(failure) = self.store.failure.clone() else {
            return;
        };
        if failure.game_id != game.id {
            return;
        }
        self.report(
            game.repository.clone(),
            Request {
                context: failure.context,
                game_id: Some(game.id.clone()),
                platform: failure.platform.or_else(|| current.map(str::to_string)),
                error: Some(failure.error),
            },
            cx,
        );
    }

    /// Settings → About → Report a bug: no game, the launcher's own issues.
    pub fn report_bug(&mut self, cx: &mut Context<Self>) {
        let request = Request {
            context: Kind::Manual,
            game_id: None,
            platform: None,
            error: None,
        };
        self.report(LAUNCHER_REPOSITORY.to_string(), request, cx);
    }

    /// Game → Settings → About → Report a bug: this console, for the game's own repository.
    pub fn report_game_bug(&mut self, game: &Game, platform: Option<&str>, cx: &mut Context<Self>) {
        let request = Request {
            context: Kind::Manual,
            game_id: Some(game.id.clone()),
            platform: platform.map(str::to_string),
            error: None,
        };
        self.report(game.repository.clone(), request, cx);
    }

    /// The banner's *View file*: the same review dialog, for the launcher's own issues.
    pub fn view_crash(&mut self) {
        if let Some(crash) = self.store.crash.clone() {
            self.show_diagnostic(LAUNCHER_REPOSITORY.to_string(), Ok(crash));
        }
    }

    pub fn dismiss_crash(&mut self) {
        self.store.crash = None;
        diagnostics::panic::dismiss(&self.backend.dirs.log);
    }

    pub fn copy(&self, text: String, cx: &mut Context<Self>) -> Result<(), String> {
        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        // The platform doesn't say whether it took the text: read it back.
        match cx.read_from_clipboard().and_then(|item| item.text()) {
            Some(copied) if copied == text => Ok(()),
            _ => Err("Can't copy to the clipboard.".to_string()),
        }
    }

    /// Opens a page of github.com in the browser; nothing else is ever opened.
    pub fn open_link(&self, url: &str) -> Result<(), String> {
        if !url.starts_with("https://github.com/") {
            return Err(format!("Only pages of github.com are opened, not {url}."));
        }
        open::that_detached(url).map_err(|e| format!("Can't open {url}: {e}"))
    }

    /// Shows a file or folder in the system's file manager.
    pub fn reveal(&self, path: &Path, cx: &mut Context<Self>) -> Result<(), String> {
        // The platform does nothing, silently, for what isn't there.
        if !path.exists() {
            return Err(format!(
                "Can't open {}: there is no such file or folder.",
                path.display()
            ));
        }
        cx.reveal_path(path);
        Ok(())
    }

    // --- Action rows ----------------------------------------------------------------------------

    /// The first click of an action with a confirmation only asks.
    pub fn confirmed(&mut self, id: &str, needs_confirmation: bool) -> bool {
        // A click elsewhere takes the question back.
        for (other, action) in &mut self.actions {
            if other != id {
                action.asking = false;
            }
        }
        let action = self.actions.entry(id.to_string()).or_default();
        if needs_confirmation && !action.asking {
            action.asking = true;
            return false;
        }
        action.asking = false;
        action.busy = true;
        action.result = None;
        true
    }

    /// Takes back the question of an action row the player moved away from; true if it was asked.
    pub fn disarm(&mut self, id: &str) -> bool {
        self.actions
            .get_mut(id)
            .is_some_and(|action| std::mem::take(&mut action.asking))
    }

    /// Another window took over: what waits for the next key or click is given up.
    pub fn window_deactivated(&mut self) {
        self.listening = None;
        for action in self.actions.values_mut() {
            action.asking = false;
        }
    }

    /// An action row's work ended: `Ok(None)` says nothing.
    pub fn done(&mut self, id: &str, result: Result<Option<String>, String>) {
        let action = self.actions.entry(id.to_string()).or_default();
        action.busy = false;
        action.result = match result {
            Ok(text) => text.map(|text| (text, false)),
            Err(error) => Some((error, true)),
        };
    }

    // --- Game settings --------------------------------------------------------------------------

    fn load_game_settings(&mut self, cx: &mut Context<Self>) {
        let on_saves = self.settings.tab == Some(Tab::Saves);
        let entered_saves = on_saves && !self.settings.on_saves;
        self.settings.on_saves = on_saves;
        if self.settings.location == self.location {
            if let (true, Some(location)) = (entered_saves, self.location.clone()) {
                self.reload_saves(location, cx);
            }
            return;
        }
        self.settings.location = self.location.clone();
        self.settings.view = None;
        self.settings.saves = None;
        self.settings.load_error = None;
        self.settings.action_error = None;
        let Some(location) = self.location.clone() else {
            return;
        };
        self.reload_settings(location.clone(), cx);
        self.reload_saves(location, cx);
    }

    fn reload_settings(&mut self, location: Location, cx: &mut Context<Self>) {
        let asked = location.clone();
        self.work(
            cx,
            move |_| settings::load_view(&asked.into()),
            move |this, view, _| {
                if this.settings.location.as_ref() == Some(&location) {
                    match view {
                        Ok(view) => this.settings.view = Some(Arc::new(view)),
                        Err(e) => this.settings.load_error = Some(e),
                    }
                }
            },
        );
    }

    pub fn reload_saves(&mut self, location: Location, cx: &mut Context<Self>) {
        let asked = location.clone();
        self.work(
            cx,
            move |_| saves::list(&asked.into()),
            move |this, list, _| {
                if this.settings.location.as_ref() == Some(&location) {
                    this.settings.saves = Some(list.map(Arc::new));
                }
            },
        );
    }

    pub fn apply_setting(&mut self, id: String, input: SettingInput, cx: &mut Context<Self>) {
        let Some(location) = self.settings.location.clone() else {
            return;
        };
        let turn = self.begin_change();
        show_number(&mut self.settings.view, &id, &input);
        let asked = location.clone();
        let key = format!("setting:{id}");
        self.work(
            cx,
            move |_| settings::apply(&asked.into(), &id, input),
            move |this, view, cx| {
                if this.settings.location.as_ref() != Some(&location) {
                    return; // the player left the page it was for
                }
                match view {
                    Ok(view) if turn == this.changes => {
                        this.settings.view = Some(Arc::new(view));
                        this.settings.action_error = None;
                    }
                    Ok(_) => {} // a later change answers for this one
                    Err(e) => {
                        this.settings.action_error = Some(e);
                        // Show what is really in the file, not the value the player tried.
                        this.revert_input(&key);
                        this.reload_settings(location, cx);
                    }
                }
            },
        );
    }

    fn begin_change(&mut self) -> u64 {
        self.changes += 1;
        self.changes
    }

    /// Makes the field `key` take its value again when next drawn.
    fn revert_input(&mut self, key: &str) {
        if let Some(field) = self.inputs.get_mut(key) {
            field.source = None;
        }
    }

    /// Ends a row of the saves, unless the player left the settings it was on.
    fn done_saves(
        &mut self,
        location: &Location,
        row: &str,
        result: Result<Option<String>, String>,
    ) {
        if self.settings.location.as_ref() == Some(location) {
            self.done(row, result);
        }
    }

    /// Asks where to write a backup of the saves and writes it.
    pub fn backup_saves(
        &mut self,
        row: String,
        game_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(location) = self.settings.location.clone() else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t("game.saves.backupDialog"))
            .set_file_name(format!("{game_id}-saves.tar.gz"))
            .add_filter("tar.gz", &["gz", "tgz"])
            .set_parent(window);
        cx.spawn(async move |this, cx| {
            let target = dialog.save_file().await;
            let _ = this.update(cx, |this, cx| {
                let Some(target) = target else {
                    this.done_saves(&location, &row, Ok(None));
                    cx.notify();
                    return;
                };
                let target = target.path().to_path_buf();
                let from = location.clone();
                this.work(
                    cx,
                    move |_| saves::export(&from.into(), &target),
                    move |this, count, _| {
                        let text = count.map(|count| {
                            Some(tf("game.saves.backedUp", &[("count", &count.to_string())]))
                        });
                        this.done_saves(&location, &row, text);
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn restore_saves(&mut self, row: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(location) = self.settings.location.clone() else {
            return;
        };
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t("game.saves.restoreDialog"))
            .add_filter("tar.gz", &["gz", "tgz"])
            .set_parent(window);
        cx.spawn(async move |this, cx| {
            let source = dialog.pick_file().await;
            let _ = this.update(cx, |this, cx| {
                let Some(source) = source else {
                    this.done_saves(&location, &row, Ok(None));
                    cx.notify();
                    return;
                };
                let source = source.path().to_path_buf();
                let from = location.clone();
                this.work(
                    cx,
                    move |_| saves::import(&from.into(), &source),
                    move |this, count, cx| {
                        let text = count.map(|count| {
                            Some(tf("game.saves.restored", &[("count", &count.to_string())]))
                        });
                        this.done_saves(&location, &row, text);
                        this.reload_saves(location, cx);
                    },
                );
                cx.notify();
            });
        })
        .detach();
    }

    pub fn delete_save(
        &mut self,
        row: String,
        folder: usize,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(location) = self.settings.location.clone() else {
            return;
        };
        let from = location.clone();
        self.work(
            cx,
            move |_| saves::delete(&from.into(), folder, &name),
            move |this, result, cx| {
                this.done_saves(&location, &row, result.map(|()| None));
                this.reload_saves(location, cx);
            },
        );
    }

    // --- The launcher's own settings ------------------------------------------------------------

    fn open_launcher_page(&mut self, cx: &mut Context<Self>) {
        if self.page.opened {
            return;
        }
        self.page.opened = true;
        self.reload_launcher_settings(cx);
        self.load_folders(cx);
        self.work(
            cx,
            |backend| net::proxy_settings(&backend.dirs.config),
            |this, proxy, _| match proxy {
                Ok(proxy) => this.show_proxy(proxy),
                Err(e) => this.page.proxy_notice = Some((e, true)),
            },
        );
        if autostart::supported() {
            self.work(
                cx,
                |_| autostart::enabled(),
                |this, enabled, _| this.page.autostart = enabled.ok(),
            );
        }
    }

    fn reload_launcher_settings(&mut self, cx: &mut Context<Self>) {
        self.work(
            cx,
            |backend| launcher_settings::load_view(&backend.dirs.config, updater::available()),
            |this, view, _| match view {
                Ok(view) => this.page.view = Some(Arc::new(view)),
                Err(e) => this.page.load_error = Some(e),
            },
        );
    }

    pub fn apply_launcher_setting(
        &mut self,
        id: String,
        input: SettingInput,
        cx: &mut Context<Self>,
    ) {
        let turn = self.begin_change();
        show_number(&mut self.page.view, &id, &input);
        let asked = id.clone();
        self.work(
            cx,
            move |backend| {
                launcher_settings::change_view(
                    &backend.dirs.config,
                    &asked,
                    input,
                    updater::available(),
                )
            },
            move |this, view, cx| match view {
                Ok(view) => {
                    if turn == this.changes {
                        this.page.view = Some(Arc::new(view));
                    }
                    this.page.action_error = None;
                    match id.as_str() {
                        "updateChannel" => this.updates.found = None,
                        "downloadLimit" => {
                            if let Err(e) = net::apply_download_limit(&this.backend.dirs.config) {
                                this.page.action_error = Some(e);
                            }
                        }
                        "minimizeToTray" => this.sync_tray(),
                        "language" => {
                            let chosen = launcher_settings::language(&this.backend.dirs.config)
                                .ok()
                                .flatten();
                            i18n::start(chosen.as_deref());
                            gpui_kit::component::set_locale(i18n::locale());
                            this.sync_tray(); // its menu follows the language as well
                        }
                        _ => {}
                    }
                }
                Err(e) => {
                    this.page.action_error = Some(e);
                    this.revert_input(&format!("setting:{id}"));
                    this.reload_launcher_settings(cx);
                }
            },
        );
    }

    /// Puts the notification area icon on or off as the settings say.
    pub fn sync_tray(&mut self) {
        let wanted = launcher_settings::behavior(&self.backend.dirs.config).is_ok_and(|b| b.tray);
        // Rebuilt rather than updated: the language may have changed.
        self.tray = None;
        if wanted {
            let labels = tray::Labels {
                show: t("launcher.tray.show").to_string(),
                quit: t("launcher.tray.quit").to_string(),
            };
            match tray::Tray::new(labels, self.tray_commands.clone()) {
                Ok(icon) => self.tray = Some(icon),
                Err(e) => self.page.action_error = Some(e),
            }
        }
    }

    fn load_folders(&mut self, cx: &mut Context<Self>) {
        self.work(
            cx,
            |backend| launcher_settings::launcher_folders(&backend.dirs, &backend.root),
            |this, folders, _| this.show_folders(folders),
        );
    }

    fn show_folders(&mut self, folders: Result<Folders, String>) {
        match folders {
            Ok(folders) => {
                // The folder is read at startup: another choice waits for a restart.
                let chosen = folders.configured.as_ref().unwrap_or(&folders.default);
                if folders.in_use.as_ref().is_some_and(|used| used != chosen) {
                    self.restart_needed = true;
                }
                self.page.folders = Some(folders);
                self.page.folders_error = None;
            }
            Err(e) => self.page.folders_error = Some(e),
        }
    }

    /// Chooses the games folder (`None`: the default); it applies on the next start.
    pub fn set_games_folder(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |backend| {
                let folder = folder.map(|f| f.to_string_lossy().into_owned());
                launcher_settings::folders::set(&backend.dirs.config, folder.as_deref())?;
                launcher_settings::launcher_folders(&backend.dirs, &backend.root)
            },
            |this, folders, _| this.show_folders(folders),
        );
    }

    pub fn pick_games_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dialog = rfd::AsyncFileDialog::new()
            .set_title(t("launcher.folders.gamesLabel"))
            .set_parent(window);
        cx.spawn(async move |this, cx| {
            if let Some(folder) = dialog.pick_folder().await {
                let folder = folder.path().to_path_buf();
                let _ = this.update(cx, |this, cx| this.set_games_folder(Some(folder), cx));
            }
        })
        .detach();
    }

    pub fn set_autostart(&mut self, on: bool, cx: &mut Context<Self>) {
        self.work(
            cx,
            move |_| autostart::set(on),
            |this, enabled, _| match enabled {
                Ok(enabled) => {
                    this.page.autostart = Some(enabled);
                    this.page.autostart_error = None;
                }
                Err(e) => this.page.autostart_error = Some(e),
            },
        );
    }

    // --- Proxy ----------------------------------------------------------------------------------

    fn show_proxy(&mut self, proxy: ProxyView) {
        self.page.draft = proxy.settings.clone();
        self.page.proxy = Some(proxy);
        self.page.forget_password = false;
        // The other fields follow the draft; the typed password is kept nowhere.
        self.inputs.remove("proxy:password");
    }

    pub fn set_proxy_mode(&mut self, mode: Mode) {
        self.page.draft.mode = mode;
    }

    pub fn set_proxy_protocol(&mut self, protocol: Protocol) {
        self.page.draft.protocol = protocol;
    }

    /// The form's values: the settings and the password change (`None` keeps the saved one).
    fn proxy_form(&self, cx: &App) -> (ProxySettings, Option<String>) {
        let value = |name: &str| {
            self.inputs
                .get(&format!("proxy:{name}"))
                .map(|field| field.text(cx))
        };
        let mut settings = self.page.draft.clone();
        if let Some(host) = value("host") {
            settings.host = host;
        }
        if let Some(port) = value("port") {
            settings.port = port.trim().parse().unwrap_or(0);
        }
        if let Some(username) = value("username") {
            settings.username = username;
        }
        if let Some(no_proxy) = value("noProxy") {
            settings.no_proxy = no_proxy;
        }
        let password = if self.page.forget_password {
            Some(String::new())
        } else {
            value("password").filter(|p| !p.is_empty())
        };
        (settings, password)
    }

    pub fn save_proxy(&mut self, cx: &mut Context<Self>) {
        let (settings, password) = self.proxy_form(cx);
        // Until it is saved, the form keeps what was typed.
        self.page.draft = settings.clone();
        self.work(
            cx,
            move |backend| net::set_proxy(&backend.dirs.config, settings, password),
            |this, saved, _| match saved {
                Ok(proxy) => {
                    this.show_proxy(proxy);
                    this.page.proxy_notice = Some((t("launcher.proxy.saved").to_string(), false));
                }
                Err(e) => this.page.proxy_notice = Some((e, true)),
            },
        );
    }

    pub fn test_proxy(&mut self, row: String, cx: &mut Context<Self>) {
        let (settings, password) = self.proxy_form(cx);
        self.work(
            cx,
            move |_| net::test_proxy(settings, password),
            move |this, result, _| {
                if this.view == View::Launcher {
                    this.done(&row, result.map(Some));
                }
            },
        );
    }

    // --- Updates --------------------------------------------------------------------------------

    fn check_updates_at_start(&mut self, cx: &mut Context<Self>) {
        if !self.updates.available {
            return;
        }
        let auto =
            launcher_settings::update_preferences(&self.backend.dirs.config).is_ok_and(|p| p.auto);
        if auto {
            self.work(cx, check_for_update, |this, found, _| {
                // Offline at startup is not worth a message; "Check now" reports failures.
                if let Ok(found) = found {
                    this.updates.found = found;
                }
            });
        }
    }

    pub fn check_launcher_update(&mut self, row: String, cx: &mut Context<Self>) {
        self.work(cx, check_for_update, move |this, found, _| {
            let text = found.map(|found| {
                let text = match &found {
                    Some(update) => tf(
                        "launcher.updates.availableResult",
                        &[("version", &update.version)],
                    ),
                    None => t("launcher.updates.latest").to_string(),
                };
                this.updates.found = found;
                Some(text)
            });
            if this.view == View::Launcher {
                this.done(&row, text);
            }
        });
    }

    /// Installs the newer release, if there is one, and restarts into it. `row` is the settings'
    /// row that asked; without one it is the sidebar's button, which alone shows the state.
    pub fn install_launcher_update(&mut self, row: Option<String>, cx: &mut Context<Self>) {
        if row.is_none() {
            self.updates.state = UpdateState::Checking;
        }
        self.work(
            cx,
            |backend| {
                let found = check_for_update(backend)?;
                if let Some(update) = &found {
                    updater::install(update)?;
                }
                Ok::<_, String>(found.is_some())
            },
            move |this, installed, cx| {
                if matches!(installed, Ok(true)) {
                    cx.quit(); // the new version has been started
                } else if let Some(row) = &row {
                    if this.view == View::Launcher {
                        this.done(row, installed.map(|_| None));
                    }
                } else {
                    match installed {
                        Ok(_) => this.updates.state = UpdateState::Current,
                        Err(e) => {
                            this.updates.failure = e;
                            this.updates.state = UpdateState::Failed;
                        }
                    }
                }
            },
        );
    }

    // --- Text inputs ----------------------------------------------------------------------------

    /// The text field `key`, showing `value`: a field that exists takes it only when it differs
    /// from what it was given last, so what is being typed stays. `commit` is told the text when
    /// the player leaves the field or presses Enter.
    #[allow(clippy::too_many_arguments)]
    pub fn input(
        &mut self,
        key: &str,
        value: &str,
        placeholder: SharedString,
        masked: bool,
        commit: Option<Commit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        let field = self.inputs.entry(key.to_string()).or_insert_with(|| Field {
            shown: None,
            typed: value.to_string(),
            committed: value.to_string(),
            source: Some(value.to_string()),
            placeholder: placeholder.clone(),
        });
        let changed = field.source.as_deref() != Some(value);
        if changed {
            field.source = Some(value.to_string());
            field.committed = value.to_string();
            field.typed = value.to_string();
        }
        let relabelled = field.placeholder != placeholder;
        field.placeholder = placeholder.clone();
        if let Some((state, _)) = &field.shown {
            let state = state.clone();
            if changed || relabelled {
                state.update(cx, |state, cx| {
                    if changed && state.value().as_ref() != value {
                        state.set_value(value.to_string(), window, cx);
                    }
                    if relabelled {
                        state.set_placeholder(placeholder, window, cx);
                    }
                });
            }
            return state;
        }
        let typed = field.typed.clone();
        let name = key.to_string();
        let limit = TEXT_LIMIT.max(typed.chars().count());
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(typed)
                .placeholder(placeholder)
                .masked(masked)
                .validate(move |text, _| accepts(&name, limit, text))
        });
        let name = key.to_string();
        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, state, event: &InputEvent, _, cx| {
                if !matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    return;
                }
                let Some(field) = this.inputs.get_mut(&name) else {
                    return;
                };
                let now = state.read(cx).value().to_string();
                if now != field.committed {
                    field.committed = now.clone();
                    if let Some(commit) = commit {
                        commit(this, &name, now, cx);
                    }
                }
            },
        );
        field.shown = Some((state.clone(), subscription));
        state
    }

    /// The fields belong to a window: a new window makes its own, with what was typed.
    pub fn forget_window(&mut self, cx: &App) {
        for field in self.inputs.values_mut() {
            if let Some((state, _)) = field.shown.take() {
                field.typed = state.read(cx).value().to_string();
            }
        }
        self.listening = None;
        self.dragging = None;
    }
}

/// Shows a number as soon as it is asked for, so that the next step of a slider starts from it
/// and not from what is still being written.
fn show_number(view: &mut Option<Arc<SettingsView>>, id: &str, input: &SettingInput) {
    let (Some(view), &SettingInput::Number { value }) = (view, input) else {
        return;
    };
    // Only a frame being drawn holds another reference, and none is while an event runs.
    let Some(view) = Arc::get_mut(view) else {
        return;
    };
    if let Some(Control::Slider { value: shown, .. }) = view
        .settings
        .iter_mut()
        .find(|s| s.id == id)
        .map(|s| &mut s.control)
    {
        *shown = value;
    }
}

fn check_for_update(backend: Arc<Backend>) -> Result<Option<updater::Update>, String> {
    let preferences = launcher_settings::update_preferences(&backend.dirs.config)?;
    updater::check(preferences.prerelease)
}

fn clone_input(input: &InputView) -> InputView {
    InputView {
        id: input.id.clone(),
        label: input.label.clone(),
        role: input.role.clone(),
        optional: input.optional,
        kinds: input.kinds.clone(),
        extensions: input.extensions.clone(),
    }
}

/// Writes what was typed in a setting's text field.
pub fn commit_setting(this: &mut Launcher, key: &str, value: String, cx: &mut Context<Launcher>) {
    let Some(id) = key.strip_prefix("setting:") else {
        return;
    };
    let input = SettingInput::Text { value };
    match this.view {
        View::Launcher => this.apply_launcher_setting(id.to_string(), input, cx),
        _ => this.apply_setting(id.to_string(), input, cx),
    }
}

/// The running job of a console: its game's install, its preparation or the game itself.
pub fn busy(store: &Store, game_id: &str, platform: &str) -> Option<String> {
    [
        store::install_job(game_id),
        store::prepare_job(game_id, platform),
        store::game_job(game_id, platform),
    ]
    .into_iter()
    .find(|job| store.is_running(job))
}

#[cfg(test)]
mod tests {
    use super::accepts;

    #[test]
    fn fields_refuse_what_they_cannot_keep() {
        assert!(accepts("proxy:port", 256, ""));
        assert!(accepts("proxy:port", 256, "65535"));
        assert!(!accepts("proxy:port", 256, "80a"));
        assert!(!accepts("proxy:port", 256, "123456"));
        assert!(accepts("setting:name", 256, &"é".repeat(256)));
        assert!(!accepts("setting:name", 256, &"é".repeat(257)));
        assert!(accepts("proxy:noProxy", 256, &"a".repeat(1000)));
    }
}
