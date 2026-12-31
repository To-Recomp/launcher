//! Installations and instances.
//!
//! One **installation** per game: a release of the game's repository, downloaded, checked and
//! unpacked. One **instance** per platform of that game, with its own data folder,
//! settings and saves. The player gives their dump once, to the instance's *prepare* step;
//! afterwards the game starts without it. See `store` for the layout.

mod github_cache;
mod release;
mod run;
mod store;

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Serialize;
use tauri::{Emitter, Manager};

use crate::settings::manifest::{Input, Manifest};
use crate::settings::Location;
pub use release::{CANCELLED, NEEDS_CONFIRMATION};
use run::{Context, Notice, Progress, RunError};
use store::{InstallationRecord, InstanceState, Library};

const DEFAULT_API: &str = "https://api.github.com";
/// Environment overrides for development and tests.
const LIBRARY_ENV: &str = "TO_RECOMP_LIBRARY";
const API_ENV: &str = "TO_RECOMP_GITHUB_API";
/// A step starts only with this much room on the game's drive.
const MIN_FREE_BYTES: u64 = 1 << 30;

/// Everything the operations depend on, so tests can point them at a temp folder and a fake
/// release server.
pub struct Env {
    pub library: Library,
    pub api: String,
    pub os: &'static str,
    pub launcher_version: &'static str,
    pub min_free_bytes: u64,
    /// GitHub API answers kept on disk.
    pub cache: github_cache::Cache,
    /// What the releases' check commands answered.
    pub checks: Checks,
}

impl Env {
    pub fn new(root: PathBuf, api: String) -> Env {
        Env {
            library: Library::new(root),
            api,
            os: std::env::consts::OS,
            launcher_version: env!("CARGO_PKG_VERSION"),
            min_free_bytes: MIN_FREE_BYTES,
            cache: github_cache::Cache::disabled(),
            checks: Checks::default(),
        }
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstallationView {
    pub game_id: String,
    pub repository: String,
    pub tag: String,
    /// What the player is asked for, from the release's `recomplauncher.json`.
    pub inputs: Vec<InputView>,
    pub prepare_label: Option<String>,
    /// False when the release runs as it is, with nothing to prepare.
    pub can_prepare: bool,
    /// A rebuild after an update starts from what the last run kept, not from the dump.
    pub keeps_copy: bool,
    /// The release can check a build (`check_instance`).
    pub checks_build: bool,
    pub instances: Vec<InstanceView>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InputView {
    pub id: String,
    pub label: String,
    pub role: String,
    pub optional: bool,
    /// `file` and/or `folder`.
    pub kinds: Vec<String>,
    /// File extensions without the dot; empty for any.
    pub extensions: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InstanceView {
    pub id: String,
    pub platform: String,
    pub state: InstanceState,
    /// The files the instance was prepared from, by input id, as the player picked them.
    pub inputs: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressEvent {
    pub job: String,
    pub fraction: Option<f64>,
    pub message: String,
    /// A task of the step's own list, when the event is about one.
    pub stage: Option<run::Stage>,
}

fn read_manifest(release_dir: &Path) -> Result<Manifest, String> {
    let path = release_dir.join("recomplauncher.json");
    let raw = fs::read_to_string(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            "This release has no recomplauncher.json, so the launcher doesn't know how to run it."
                .to_string()
        }
        _ => format!("Can't read {}: {e}", path.display()),
    })?;
    let manifest = Manifest::parse(&raw)?;
    if manifest.start.is_none() {
        return Err("Invalid recomplauncher.json: it has no `start` command.".to_string());
    }
    Ok(manifest)
}

fn input_view(input: &Input) -> InputView {
    let mut kinds: Vec<String> = Vec::new();
    let mut extensions: Vec<String> = Vec::new();
    for format in &input.formats {
        if !kinds.contains(&format.kind) {
            kinds.push(format.kind.clone());
        }
        extensions.extend(format.extensions.iter().cloned());
    }
    if kinds.is_empty() {
        kinds.push("file".to_string());
    }
    InputView {
        id: input.id.clone(),
        label: input.label.clone().unwrap_or_else(|| input.id.clone()),
        role: input.role().to_string(),
        optional: input.optional,
        kinds,
        extensions,
    }
}

fn installation_view(
    env: &Env,
    game_id: &str,
    record: &InstallationRecord,
) -> Result<InstallationView, String> {
    let manifest = read_manifest(&env.library.release_dir(game_id)?)?;
    let mut instances = Vec::new();
    for (id, instance) in env.library.instances(game_id)? {
        let location = env.library.location(game_id, &id)?;
        let checked = env.checks.verdict(game_id, &id, &record.tag);
        instances.push(InstanceView {
            state: store::instance_state(&manifest, record, &instance, &location, checked),
            id,
            platform: instance.platform,
            inputs: instance.inputs,
        });
    }
    Ok(InstallationView {
        game_id: game_id.to_string(),
        repository: record.repository.clone(),
        tag: record.tag.clone(),
        inputs: manifest.inputs.iter().map(input_view).collect(),
        prepare_label: manifest.prepare.as_ref().and_then(|p| p.label.clone()),
        can_prepare: manifest.prepare.is_some() || !manifest.inputs.is_empty(),
        keeps_copy: manifest.prepare.as_ref().is_some_and(|p| p.keeps_copy),
        checks_build: manifest
            .prepare
            .as_ref()
            .is_some_and(|p| !p.check_args.is_empty()),
        instances,
    })
}

/// The installed games and their instances. A damaged installation is skipped, not fatal.
pub fn snapshot(env: &Env) -> Vec<InstallationView> {
    env.library
        .installed_games()
        .into_iter()
        .filter_map(|id| {
            let record = env.library.installation(&id).ok()??;
            installation_view(env, &id, &record).ok()
        })
        .collect()
}

/// Downloads, verifies and unpacks the newest release of `repository`. Instances are kept.
pub fn install(
    env: &Env,
    game_id: &str,
    repository: &str,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<InstallationView, String> {
    let game_dir = env.library.game_dir(game_id)?;
    progress(Progress {
        fraction: None,
        message: "Looking for the latest release".into(),
        ..Progress::default()
    });
    // An install asks GitHub even within the cache's TTL, so it never misses a release just published.
    let release = release::latest_release(&env.api, repository, env.os, &env.cache, true)?;

    if let Some(current) = env.library.installation(game_id)? {
        if current.tag == release.tag && env.library.release_dir(game_id)?.exists() {
            progress(Progress {
                fraction: Some(1.0),
                message: format!("{} is already installed", release.tag),
                ..Progress::default()
            });
            return installation_view(env, game_id, &current);
        }
    }

    let work = game_dir.join(".installing");
    let _ = fs::remove_dir_all(&work);
    let result = download_and_unpack(env, game_id, repository, &release, &work, cancel, progress);
    let _ = fs::remove_dir_all(&work);
    result
}

fn download_and_unpack(
    env: &Env,
    game_id: &str,
    repository: &str,
    release: &release::Release,
    work: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<InstallationView, String> {
    let archive = work.join(&release.asset.name);
    let message = format!("Downloading {}", release.asset.name);
    release::download(
        &release.asset.browser_download_url,
        &archive,
        &release.sha256,
        cancel,
        &mut |done, total| {
            let fraction = total
                .filter(|t| *t > 0)
                .map(|t| 0.9 * done as f64 / t as f64);
            progress(Progress {
                fraction,
                message: message.clone(),
                ..Progress::default()
            });
        },
    )?;

    progress(Progress {
        fraction: Some(0.92),
        message: "Unpacking".into(),
        ..Progress::default()
    });
    let unpacked = work.join("release");
    release::extract(&archive, &unpacked)?;
    read_manifest(&unpacked)?; // a release the launcher can't run is never installed

    let release_dir = env.library.release_dir(game_id)?;
    // A check still running would keep the release's files in use.
    let checks: Vec<_> = env
        .library
        .instances(game_id)?
        .into_iter()
        .map(|(id, _)| env.checks.of(game_id, &id))
        .collect();
    let _held: Vec<_> = checks.iter().map(|check| check.hold()).collect();
    let old = work.join("previous");
    if release_dir.exists() {
        fs::rename(&release_dir, &old)
            .map_err(|e| format!("Can't replace the installed release: {e}"))?;
    }
    if let Err(e) = fs::rename(&unpacked, &release_dir) {
        if old.exists() {
            let _ = fs::rename(&old, &release_dir);
        }
        return Err(format!("Can't install the release: {e}"));
    }
    let record = InstallationRecord {
        repository: repository.to_string(),
        tag: release.tag.clone(),
        asset: release.asset.name.clone(),
        sha256: release.sha256.clone(),
    };
    env.library.save_installation(game_id, &record)?;
    drop(_held);
    progress(Progress {
        fraction: Some(1.0),
        message: format!("Installed {}", release.tag),
        ..Progress::default()
    });
    installation_view(env, game_id, &record)
}

/// Checks the files the player picked against the manifest's inputs.
fn validate_inputs(manifest: &Manifest, picked: &BTreeMap<String, PathBuf>) -> Result<(), String> {
    for (id, path) in picked {
        let input = manifest
            .inputs
            .iter()
            .find(|i| &i.id == id)
            .ok_or_else(|| format!("This game doesn't ask for `{id}`."))?;
        let label = input.label.as_deref().unwrap_or(id);
        let meta = fs::metadata(path)
            .map_err(|_| format!("{label}: {} doesn't exist.", path.display()))?;
        let view = input_view(input);
        let kind = if meta.is_dir() { "folder" } else { "file" };
        if !view.kinds.iter().any(|k| k == kind) {
            return Err(format!(
                "{label}: pick a {} here, not a {kind}.",
                view.kinds.join(" or ")
            ));
        }
        if meta.is_file() && !view.extensions.is_empty() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !view.extensions.iter().any(|e| e.eq_ignore_ascii_case(&ext)) {
                return Err(format!(
                    "{label}: expected a .{} file.",
                    view.extensions.join(" or .")
                ));
            }
        }
    }
    Ok(())
}

/// Runs the release's prepare step for one instance, once the player gave their files; with
/// `keeps_copy` a rebuild after an update needs none.
///
/// When the step finds the discs are not the tested ones (a `warn`, or an unsupported release,
/// told right after its verification) it is stopped there and this answers `NEEDS_CONFIRMATION`,
/// with what it said kept in the instance. The player then decides: running again with
/// `acknowledged` goes on (the step's `--resume` skips what is done). The same discs are not
/// asked about twice.
pub fn prepare(
    env: &Env,
    game_id: &str,
    platform: &str,
    picked: BTreeMap<String, PathBuf>,
    acknowledged: bool,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<InstanceView, String> {
    let library = &env.library;
    let record = library
        .installation(game_id)?
        .ok_or("This game isn't installed yet.")?;
    let release_dir = library.release_dir(game_id)?;
    let manifest = read_manifest(&release_dir)?;
    let id = store::instance_id(platform);
    let location = library.location(game_id, &id)?;
    // One run at a time on an instance, and what was checked is about to change.
    let check = env.checks.of(game_id, &id);
    let _held = check.hold();
    let mut instance = library.instance_record(game_id, &id, platform)?;

    validate_inputs(&manifest, &picked)?;
    let rebuild_from_kept = manifest.prepare.as_ref().is_some_and(|p| p.keeps_copy)
        && picked.is_empty()
        && instance.prepared_release.is_some()
        && !instance.inputs_changed;

    // The player's files: earlier picks that still exist, overridden by new ones.
    let mut inputs: BTreeMap<String, PathBuf> = instance
        .inputs
        .iter()
        .map(|(k, v)| (k.clone(), PathBuf::from(v)))
        .filter(|(_, p)| p.exists())
        .collect();
    let new_files = !picked.is_empty();
    inputs.extend(picked);
    let earlier_notes = std::mem::take(&mut instance.prepare_notes);
    // The step doesn't say again what a verification it resumes found: with the same files (going on
    // after the player's answer, asking again after a refusal, a rebuild) it starts from what it said.
    // Choosing another file clears it (`set_input`), and new files in this very call start afresh.
    let mut notes = if acknowledged || !new_files {
        earlier_notes.clone()
    } else {
        store::PrepareNotes::default()
    };
    // What the step had said when it told the release: what the player is asked about.
    let mut told: Option<store::PrepareNotes> = None;
    let mut held = false;
    let hold = AtomicBool::new(false);

    fs::create_dir_all(&location.data)
        .map_err(|e| format!("Can't create {}: {e}", location.data.display()))?;

    if let Some(prepare) = &manifest.prepare {
        let free = fs4::available_space(&location.data).unwrap_or(u64::MAX);
        if free < env.min_free_bytes {
            return Err(format!(
                "Not enough free space: the preparation needs at least {} GB on this drive.",
                env.min_free_bytes.div_ceil(1 << 30)
            ));
        }
        let ctx = Context {
            location: &location,
            manifest: &manifest,
            inputs: &inputs,
            without_copy: rebuild_from_kept,
        };
        let launch = run::build(
            &ctx,
            &prepare.program,
            &prepare.args,
            &prepare.env,
            env.launcher_version,
        )?
        .cancellable(
            &location,
            &prepare.cancel_args,
            library.instance_dir(game_id, &id)?.join("prepare.cancel"),
        )?;
        let tmp = release_dir.join(".recomplauncher-tmp");
        let log = library.instance_dir(game_id, &id)?.join("prepare.log");
        progress(Progress {
            fraction: None,
            message: prepare
                .label
                .clone()
                .unwrap_or_else(|| "Preparing the game".into()),
            ..Progress::default()
        });
        let ran = run::run_prepare(&launch, &release_dir, &tmp, &log, cancel, &hold, &mut |p| {
            if let Some(notice) = &p.notice {
                notes.record(notice);
                if matches!(notice, Notice::Release(_)) && told.is_none() {
                    told = Some(notes.clone());
                    let agreed = acknowledged || instance.accepted_notes.as_ref() == Some(&notes);
                    if notes.needs_attention() && !agreed {
                        held = true;
                        hold.store(true, Ordering::Relaxed);
                    }
                }
            }
            progress(p);
        });
        let held = held && matches!(ran, Err(RunError::Cancelled));
        // What the step said about the files is worth keeping when it fails too, but a failure
        // that said nothing doesn't create an instance. A step stopped to ask the player keeps
        // the files too, so that going on doesn't ask for them again.
        if ran.is_err() && (held || notes != earlier_notes) {
            instance.prepare_notes = notes.clone();
            if held {
                instance.inputs = inputs
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_string_lossy().into_owned()))
                    .collect();
            }
            library.save_instance_record(game_id, &id, &instance)?;
        }
        if held {
            return Err(NEEDS_CONFIRMATION.to_string());
        }
        ran.map_err(|e| match e {
            RunError::Cancelled => CANCELLED.to_string(),
            RunError::Failed(message) => message,
        })?;
    } else if let Some(missing) = manifest
        .inputs
        .iter()
        .find(|i| !i.optional && !inputs.contains_key(&i.id))
    {
        return Err(format!(
            "Missing file: {}.",
            missing.label.as_deref().unwrap_or(&missing.id)
        ));
    }

    instance.inputs = inputs
        .iter()
        .map(|(k, v)| (k.clone(), v.to_string_lossy().into_owned()))
        .collect();
    instance.prepared_release = Some(record.tag.clone());
    instance.inputs_changed = false;
    instance.prepare_notes = notes;
    instance.accepted_notes = told.filter(store::PrepareNotes::needs_attention);
    library.save_instance_record(game_id, &id, &instance)?;

    let state = store::instance_state(&manifest, &record, &instance, &location, None);
    if state != InstanceState::Ready {
        return Err("The preparation finished but the game's files aren't all there. The log has the details.".to_string());
    }
    progress(Progress {
        fraction: Some(1.0),
        message: "Ready to play".into(),
        ..Progress::default()
    });
    Ok(InstanceView {
        id,
        platform: platform.to_string(),
        state,
        inputs: instance.inputs,
    })
}

/// Chooses another file for one input of an instance **without** preparing anything: the choice is kept,
/// and a prepared instance is marked as needing a new build from it (the player starts that when they
/// want). Choosing the file already in use changes nothing.
pub fn set_input(
    env: &Env,
    game_id: &str,
    platform: &str,
    input_id: &str,
    picked: PathBuf,
) -> Result<InstanceView, String> {
    let library = &env.library;
    let record = library
        .installation(game_id)?
        .ok_or("This game isn't installed yet.")?;
    let manifest = read_manifest(&library.release_dir(game_id)?)?;
    let id = store::instance_id(platform);
    let location = library.location(game_id, &id)?;
    let mut instance = library.instance_record(game_id, &id, platform)?;

    validate_inputs(
        &manifest,
        &BTreeMap::from([(input_id.to_string(), picked.clone())]),
    )?;
    let same = instance.inputs.get(input_id).is_some_and(|current| {
        let current = Path::new(current);
        current == picked || matches!((fs::canonicalize(current), fs::canonicalize(&picked)), (Ok(a), Ok(b)) if a == b)
    });
    if !same {
        instance
            .inputs
            .insert(input_id.to_string(), picked.to_string_lossy().into_owned());
        if instance.prepared_release.is_some() {
            instance.inputs_changed = true;
        }
        // What the step said was about the other file.
        instance.prepare_notes = store::PrepareNotes::default();
        instance.accepted_notes = None;
        library.save_instance_record(game_id, &id, &instance)?;
    }
    let checked = env.checks.verdict(game_id, &id, &record.tag);
    Ok(InstanceView {
        state: store::instance_state(&manifest, &record, &instance, &location, checked),
        id,
        platform: platform.to_string(),
        inputs: instance.inputs,
    })
}

/// Starts the game of a ready instance, without the dump. `on_exit` gets the exit code.
pub fn start(
    env: &Env,
    game_id: &str,
    platform: &str,
    on_exit: impl FnOnce(Option<i32>) + Send + 'static,
) -> Result<(), String> {
    let library = &env.library;
    let record = library
        .installation(game_id)?
        .ok_or("This game isn't installed yet.")?;
    let manifest = read_manifest(&library.release_dir(game_id)?)?;
    let id = store::instance_id(platform);
    let location = library.location(game_id, &id)?;
    let instance = library.instance_record(game_id, &id, platform)?;
    let checked = env.checks.verdict(game_id, &id, &record.tag);
    if store::instance_state(&manifest, &record, &instance, &location, checked)
        != InstanceState::Ready
    {
        return Err("This game isn't ready: prepare it first.".to_string());
    }

    let inputs: BTreeMap<String, PathBuf> = instance
        .inputs
        .iter()
        .map(|(k, v)| (k.clone(), PathBuf::from(v)))
        .collect();
    let ctx = Context {
        location: &location,
        manifest: &manifest,
        inputs: &inputs,
        without_copy: false,
    };
    let start = manifest
        .start
        .as_ref()
        .expect("read_manifest checks `start`");
    let mut launch = run::build(
        &ctx,
        &start.program,
        &start.args,
        &start.env,
        env.launcher_version,
    )?;
    // The player's own choices (settings that go on the command line) come last.
    launch.args.extend(crate::settings::launch_args(&location)?);

    fs::create_dir_all(&location.data)
        .map_err(|e| format!("Can't create {}: {e}", location.data.display()))?;
    let log = library.instance_dir(game_id, &id)?.join("game.log");
    let mut child = run::spawn_game(&launch, &location.install, &log)?;
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        run::append_log(
            &log,
            &format!(
                "-- exited with code {}",
                code.map_or("none".to_string(), |c| c.to_string())
            ),
        );
        on_exit(code);
    });
    Ok(())
}

/// Asks the release's check command whether the build of a prepared instance is still current, and
/// answers with the instance as it then stands. It is asked once per installed release, until the
/// next preparation or deletion; nothing is run for a release without the command, an instance that
/// was never prepared, or while another check or a preparation holds the instance.
pub fn check_instance(env: &Env, game_id: &str, platform: &str) -> Result<InstanceView, String> {
    let library = &env.library;
    let record = library
        .installation(game_id)?
        .ok_or("This game isn't installed yet.")?;
    let release_dir = library.release_dir(game_id)?;
    let manifest = read_manifest(&release_dir)?;
    let id = store::instance_id(platform);
    let location = library.location(game_id, &id)?;
    let instance = library.instance_record(game_id, &id, platform)?;

    if let Some(prepare) = &manifest.prepare {
        let check = env.checks.of(game_id, &id);
        let free = check.run.try_lock();
        if free.is_ok()
            && !prepare.check_args.is_empty()
            && instance.prepared_release.is_some()
            && check
                .verdict
                .lock()
                .unwrap()
                .as_ref()
                .is_none_or(|(of, _)| *of != record.tag)
        {
            let inputs: BTreeMap<String, PathBuf> = instance
                .inputs
                .iter()
                .map(|(k, v)| (k.clone(), PathBuf::from(v)))
                .filter(|(_, p)| p.exists())
                .collect();
            let ctx = Context {
                location: &location,
                manifest: &manifest,
                inputs: &inputs,
                without_copy: true,
            };
            let dir = library.instance_dir(game_id, &id)?;
            let launch = run::build(
                &ctx,
                &prepare.program,
                &prepare.check_args,
                &prepare.env,
                env.launcher_version,
            )
            .and_then(|launch| {
                launch.cancellable(&location, &prepare.cancel_args, dir.join("check.cancel"))
            });
            // A command that can't even be put together is a check that can't tell.
            let verdict = launch.ok().and_then(|launch| {
                run::run_check(
                    &launch,
                    &release_dir,
                    &dir.join("check-tmp"),
                    &dir.join("check.log"),
                    &check.abort,
                )
            });
            // One that was interrupted is asked again.
            if !check.abort.load(Ordering::Relaxed) {
                *check.verdict.lock().unwrap() = Some((record.tag.clone(), verdict));
            }
        }
    }
    let checked = env.checks.verdict(game_id, &id, &record.tag);
    Ok(InstanceView {
        state: store::instance_state(&manifest, &record, &instance, &location, checked),
        id,
        platform: platform.to_string(),
        inputs: instance.inputs,
    })
}

pub fn read_log(
    env: &Env,
    game_id: &str,
    platform: &str,
    kind: &str,
    max_lines: usize,
) -> Result<String, String> {
    let file = match kind {
        "prepare" => "prepare.log",
        "game" => "game.log",
        other => return Err(format!("There is no `{other}` log.")),
    };
    let dir = env
        .library
        .instance_dir(game_id, &store::instance_id(platform))?;
    Ok(run::tail(&dir.join(file), max_lines))
}

/// Deletes what a preparation made for an instance (its files and logs), so the game can be prepared
/// again. The paths the manifest lists in `saves` are kept, and found again by the next preparation; so
/// are the files the player chose (in the record, which then only says that nothing is prepared).
pub fn remove_build(env: &Env, game_id: &str, platform: &str) -> Result<(), String> {
    let id = store::instance_id(platform);
    let dir = env.library.instance_dir(game_id, &id)?;
    if !dir.exists() {
        return Ok(());
    }
    let manifest = read_manifest(&env.library.release_dir(game_id)?)?;
    let location = env.library.location(game_id, &id)?;
    let check = env.checks.of(game_id, &id);
    let _held = check.hold();
    let mut keep: Vec<PathBuf> = manifest
        .saves
        .iter()
        .filter_map(|save| location.resolve(save).ok())
        .filter(|path| path.starts_with(&dir))
        .collect();
    let fail = |e: std::io::Error| format!("Can't delete the build: {e}");
    let chosen = env
        .library
        .instance_record(game_id, &id, platform)
        .map(|record| record.inputs)
        .unwrap_or_default();
    if chosen.is_empty() {
        // The record goes first: whatever happens next, the instance no longer counts as prepared.
        match fs::remove_file(dir.join("instance.json")) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(fail(e)),
            _ => {}
        }
    } else {
        env.library.save_instance_record(
            game_id,
            &id,
            &store::InstanceRecord {
                platform: platform.to_string(),
                inputs: chosen,
                prepared_release: None,
                inputs_changed: false,
                prepare_notes: store::PrepareNotes::default(),
                accepted_notes: None,
            },
        )?;
        keep.push(dir.join("instance.json"));
    }
    prune(&dir, &keep).map_err(fail)?;
    let _ = fs::remove_dir(&dir); // only when nothing was kept
    Ok(())
}

/// Removes everything under `dir` except the `keep` paths (and the folders leading to them).
fn prune(dir: &Path, keep: &[PathBuf]) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if keep.contains(&path) {
            continue;
        }
        if path.symlink_metadata()?.is_dir() {
            if keep.iter().any(|kept| kept.starts_with(&path)) {
                prune(&path, keep)?;
            } else {
                fs::remove_dir_all(&path)?;
            }
        } else {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// The checks of this session, by game and instance.
#[derive(Clone, Default)]
pub struct Checks(Arc<Mutex<ByInstance>>);

/// Checks by game and instance id.
type ByInstance = HashMap<(String, String), Arc<Check>>;

#[derive(Default)]
pub struct Check {
    /// Held while the check command runs, and by whatever must not run beside it.
    run: Mutex<()>,
    /// Tells a running check to stop.
    abort: AtomicBool,
    /// The release the command was asked about and its answer (`None`: it couldn't tell).
    verdict: Mutex<Option<(String, Option<bool>)>>,
}

impl Checks {
    fn of(&self, game_id: &str, instance: &str) -> Arc<Check> {
        let key = (game_id.to_string(), instance.to_string());
        Arc::clone(self.0.lock().unwrap().entry(key).or_default())
    }

    /// Whether the build is up to date, when the check of this release said.
    fn verdict(&self, game_id: &str, instance: &str, tag: &str) -> Option<bool> {
        let check = self.of(game_id, instance);
        let verdict = check.verdict.lock().unwrap();
        verdict
            .as_ref()
            .filter(|(of, _)| of == tag)
            .and_then(|(_, answer)| *answer)
    }
}

impl Check {
    /// Stops a running check, forgets its answer and keeps another from starting.
    fn hold(&self) -> MutexGuard<'_, ()> {
        self.abort.store(true, Ordering::Relaxed);
        let held = self.run.lock().unwrap_or_else(|e| e.into_inner());
        self.abort.store(false, Ordering::Relaxed);
        *self.verdict.lock().unwrap() = None;
        held
    }
}

/// Running jobs by key (`install:<game>`, `prepare:<game>/<instance>`, `game:<game>/<instance>`):
/// each holds the flag that cancels it, and a key can only run once at a time.
#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>);

pub struct JobGuard {
    jobs: Jobs,
    key: String,
    pub cancel: Arc<AtomicBool>,
}

impl Jobs {
    pub fn begin(&self, key: &str) -> Result<JobGuard, String> {
        let mut jobs = self.0.lock().unwrap();
        if jobs.contains_key(key) {
            return Err("That is already running.".to_string());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        jobs.insert(key.to_string(), Arc::clone(&cancel));
        Ok(JobGuard {
            jobs: self.clone(),
            key: key.to_string(),
            cancel,
        })
    }

    pub fn cancel(&self, key: &str) {
        if let Some(flag) = self.0.lock().unwrap().get(key) {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.jobs.0.lock().unwrap().remove(&self.key);
    }
}

/// The folder the games live in for this session, found once at startup: a change of the
/// setting applies on the next start, and jobs never see the folder move under them.
pub struct LibraryRoot(Result<PathBuf, String>);

impl LibraryRoot {
    pub fn resolve(app: &tauri::AppHandle) -> LibraryRoot {
        LibraryRoot(find_root(app))
    }
}

pub(crate) fn default_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| format!("No place to keep the games: {e}"))?
        .join("games"))
}

fn find_root(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    if let Some(root) = std::env::var_os(LIBRARY_ENV) {
        return Ok(PathBuf::from(root));
    }
    let chosen = crate::launcher_settings::config_dir(app)
        .and_then(|dir| crate::launcher_settings::folders::configured(&dir))?;
    match chosen {
        Some(folder) => {
            crate::launcher_settings::folders::validate(&folder).map_err(|e| {
                format!(
                    "The games folder can't be used. {e} Choose another in the launcher settings."
                )
            })?;
            Ok(folder)
        }
        None => default_root(app),
    }
}

/// The games folder of this session, `None` when it couldn't be opened.
pub(crate) fn root_in_use(app: &tauri::AppHandle) -> Option<PathBuf> {
    app.state::<LibraryRoot>().0.clone().ok()
}

pub(crate) fn app_env(app: &tauri::AppHandle) -> Result<Env, String> {
    let root = app.state::<LibraryRoot>().0.clone()?;
    let api = std::env::var(API_ENV).unwrap_or_else(|_| DEFAULT_API.to_string());
    let cache = app
        .path()
        .app_data_dir()
        .map(|dir| dir.join("github"))
        .map_err(|e| format!("No place to keep GitHub's answers: {e}"))?;
    let mut env = Env::new(root, api);
    env.cache = github_cache::Cache::in_dir(cache);
    env.checks = app.state::<Checks>().inner().clone();
    Ok(env)
}

fn reporter(app: &tauri::AppHandle, job: &str) -> impl FnMut(Progress) {
    let app = app.clone();
    let job = job.to_string();
    move |p: Progress| {
        let _ = app.emit(
            "library-progress",
            ProgressEvent {
                job: job.clone(),
                fraction: p.fraction,
                message: p.message,
                stage: p.stage,
            },
        );
    }
}

#[tauri::command(async)]
pub fn library_snapshot(app: tauri::AppHandle) -> Result<Vec<InstallationView>, String> {
    Ok(snapshot(&app_env(&app)?))
}

#[tauri::command(async)]
pub fn install_game(
    app: tauri::AppHandle,
    jobs: tauri::State<Jobs>,
    game_id: String,
    repository: String,
) -> Result<InstallationView, String> {
    let env = app_env(&app)?;
    let key = format!("install:{game_id}");
    let guard = jobs.begin(&key)?;
    install(
        &env,
        &game_id,
        &repository,
        &guard.cancel,
        &mut reporter(&app, &key),
    )
}

/// The latest releases of a game's repository, for the home page.
#[tauri::command(async)]
pub fn game_releases(
    app: tauri::AppHandle,
    repository: String,
    refresh: Option<bool>,
) -> Result<Vec<release::ReleaseNote>, String> {
    let env = app_env(&app)?;
    release::recent_releases(
        &env.api,
        &repository,
        3,
        &env.cache,
        refresh.unwrap_or(false),
    )
}

/// The license of a game's repository, for its About page.
#[tauri::command(async)]
pub fn game_license(
    app: tauri::AppHandle,
    repository: String,
) -> Result<Option<release::RepositoryLicense>, String> {
    let env = app_env(&app)?;
    release::repository_license(&env.api, &repository, &env.cache)
}

/// The release an install would fetch now (the newest one with a build for this OS), to tell an
/// installed game that a newer one exists. It reads the same cached GitHub listing as the home page's
/// notes, so an update check costs a request at most every 15 minutes.
#[tauri::command(async)]
pub fn latest_release_tag(app: tauri::AppHandle, repository: String) -> Result<String, String> {
    let env = app_env(&app)?;
    release::latest_release(&env.api, &repository, env.os, &env.cache, false)
        .map(|release| release.tag)
}

/// Remembers another file for one input of an instance, without preparing it (see `set_input`).
#[tauri::command(async)]
pub fn set_instance_input(
    app: tauri::AppHandle,
    jobs: tauri::State<Jobs>,
    game_id: String,
    platform: String,
    input_id: String,
    path: String,
) -> Result<InstanceView, String> {
    let env = app_env(&app)?;
    // Not while a preparation or the game runs on this instance: they read these files.
    let instance = store::instance_id(&platform);
    let _preparing = jobs.begin(&format!("prepare:{game_id}/{instance}"))?;
    let _playing = jobs.begin(&format!("game:{game_id}/{instance}"))?;
    set_input(&env, &game_id, &platform, &input_id, PathBuf::from(path))
}

#[tauri::command(async)]
pub fn prepare_instance(
    app: tauri::AppHandle,
    jobs: tauri::State<Jobs>,
    game_id: String,
    platform: String,
    inputs: BTreeMap<String, String>,
    acknowledged: bool,
) -> Result<InstanceView, String> {
    let env = app_env(&app)?;
    let key = format!("prepare:{game_id}/{}", store::instance_id(&platform));
    let guard = jobs.begin(&key)?;
    let picked = inputs
        .into_iter()
        .map(|(k, v)| (k, PathBuf::from(v)))
        .collect();
    prepare(
        &env,
        &game_id,
        &platform,
        picked,
        acknowledged,
        &guard.cancel,
        &mut reporter(&app, &key),
    )
}

#[tauri::command(async)]
pub fn start_game(
    app: tauri::AppHandle,
    jobs: tauri::State<Jobs>,
    game_id: String,
    platform: String,
) -> Result<(), String> {
    let env = app_env(&app)?;
    let instance = store::instance_id(&platform);
    let key = format!("game:{game_id}/{instance}");
    let guard = jobs.begin(&key)?;
    let exited = app.clone();
    start(&env, &game_id, &platform, move |code| {
        let _ = exited.emit(
            "library-game-exited",
            serde_json::json!({ "job": key, "code": code }),
        );
        drop(guard); // the game can be started again
    })?;
    // The game runs on its own: the launcher only has to stay for what it reports afterwards.
    let quits = crate::launcher_settings::config_dir(&app)
        .and_then(|dir| crate::launcher_settings::behavior(&dir))
        .is_ok_and(|b| b.close_on_launch);
    if quits {
        app.exit(0);
    }
    Ok(())
}

/// Runs the release's check command for a prepared instance, when it has one (see `check_instance`).
#[tauri::command(async)]
pub fn check_instance_build(
    app: tauri::AppHandle,
    game_id: String,
    platform: String,
) -> Result<InstanceView, String> {
    check_instance(&app_env(&app)?, &game_id, &platform)
}

/// Stops an install or a preparation.
#[tauri::command]
pub fn cancel_job(jobs: tauri::State<Jobs>, job: String) {
    jobs.cancel(&job);
}

/// Deletes the build of an instance, to prepare the game again from scratch.
#[tauri::command(async)]
pub fn delete_build(
    app: tauri::AppHandle,
    jobs: tauri::State<Jobs>,
    game_id: String,
    platform: String,
) -> Result<(), String> {
    let env = app_env(&app)?;
    let instance = store::instance_id(&platform);
    // Neither a preparation nor the game may be running on it.
    let _preparing = jobs.begin(&format!("prepare:{game_id}/{instance}"))?;
    let _playing = jobs.begin(&format!("game:{game_id}/{instance}"))?;
    remove_build(&env, &game_id, &platform)
}

#[tauri::command(async)]
pub fn read_instance_log(
    app: tauri::AppHandle,
    game_id: String,
    platform: String,
    kind: String,
) -> Result<String, String> {
    read_log(&app_env(&app)?, &game_id, &platform, &kind, 200)
}

/// Where the settings of an instance live, once its game is installed.
#[tauri::command(async)]
pub fn instance_location(
    app: tauri::AppHandle,
    game_id: String,
    platform: String,
) -> Result<Option<Location>, String> {
    let env = app_env(&app)?;
    if env.library.installation(&game_id)?.is_none() {
        return Ok(None);
    }
    let location = env
        .library
        .location(&game_id, &store::instance_id(&platform))?;
    Ok(Some(Location {
        install_dir: location.install.to_string_lossy().into_owned(),
        data_dir: Some(location.data.to_string_lossy().into_owned()),
    }))
}

/// The last `max_lines` lines of a log file.
pub fn tail_of(path: &Path, max_lines: usize) -> String {
    run::tail(path, max_lines)
}

/// What a diagnostic file says about one instance, and the paths it must hide. A game that failed
/// to install has no release: the subject then only knows the library.
pub fn diagnostic_subject(
    env: &Env,
    game_id: &str,
    platform: &str,
    log_file: Option<&str>,
) -> Result<crate::diagnostics::Subject, String> {
    let instance_id = store::instance_id(platform);
    let mut paths = vec![(
        env.library.root().to_string_lossy().into_owned(),
        "{library}".to_string(),
    )];
    let mut game = crate::diagnostics::Game {
        id: game_id.to_string(),
        release: None,
        platform: platform.to_string(),
        state: "not installed".to_string(),
    };
    if let Some(record) = env.library.installation(game_id)? {
        let location = env.library.location(game_id, &instance_id)?;
        paths.push((
            location.data.to_string_lossy().into_owned(),
            "{data}".to_string(),
        ));
        paths.push((
            location.install.to_string_lossy().into_owned(),
            "{install}".to_string(),
        ));
        game.release = Some(record.tag.clone());
        game.state = "unknown".to_string();
        let instance = env
            .library
            .instances(game_id)?
            .into_iter()
            .find(|(id, _)| *id == instance_id)
            .map(|(_, instance)| instance);
        if let Some(instance) = instance {
            for (id, path) in &instance.inputs {
                paths.push((path.clone(), format!("{{input:{id}}}")));
            }
            if let Ok(manifest) = read_manifest(&env.library.release_dir(game_id)?) {
                let checked = env.checks.verdict(game_id, &instance_id, &record.tag);
                game.state = match store::instance_state(
                    &manifest, &record, &instance, &location, checked,
                ) {
                    InstanceState::NotPrepared => "not prepared",
                    InstanceState::Ready => "ready",
                    InstanceState::NeedsRebuild => "needs rebuild",
                }
                .to_string();
            }
        } else {
            game.state = "not prepared".to_string();
        }
    }
    let log = log_file.map(|file| {
        env.library
            .instance_dir(game_id, &instance_id)
            .map(|dir| dir.join(file))
    });
    Ok(crate::diagnostics::Subject {
        game,
        paths,
        log: log.transpose()?,
    })
}

#[cfg(test)]
mod tests;
