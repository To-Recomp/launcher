//! Installations, instances and what the launcher is doing with them. Pure state: the app runs
//! the work off the UI thread and reports back here.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::diagnostics::{Created, Kind};
use crate::i18n::{t, tf};
use crate::library::{
    instance_id, InstallationView, InstanceState, ProgressEvent, Stage, StageEvent, CANCELLED,
    NEEDS_CONFIRMATION,
};

use super::model::GameState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub tone: Tone,
    pub text: String,
}

impl Status {
    pub fn new(tone: Tone, text: impl Into<String>) -> Status {
        Status {
            tone,
            text: text.into(),
        }
    }
}

/// What a diagnostic file can be made about: the last install, preparation or game run that
/// failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub context: Kind,
    pub game_id: String,
    /// The console that failed; none for an install, which belongs to the whole game.
    pub platform: Option<String>,
    pub error: String,
}

/// The diagnostic file the player is asked to review, or why it could not be made.
pub struct Diagnostic {
    /// `owner/name` whose issues the file is meant for.
    pub repository: String,
    pub file: Result<Created, String>,
    pub copied: bool,
    /// Why copying or opening, last asked from the dialog, failed.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Running,
    Ok,
    Skipped,
    Failed,
    Cancelled,
}

/// One task of a running step, for the list under the progress bar.
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub id: String,
    pub title: String,
    /// 1-based position and number of tasks of the step.
    pub index: u32,
    pub count: u32,
    pub state: TaskState,
    /// 0 to 1 while running, when the task counts its work.
    pub fraction: Option<f64>,
    /// What the task is doing right now.
    pub text: String,
    /// How long it took, once ended.
    pub seconds: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub fraction: Option<f64>,
    pub message: String,
}

/// How often a game is asked about a newer release (the backend keeps GitHub's answer as long),
/// and the wait after a failure.
const UPDATE_CHECK: Duration = Duration::from_secs(15 * 60);
const UPDATE_RETRY: Duration = Duration::from_secs(60);

pub fn install_job(game_id: &str) -> String {
    format!("install:{game_id}")
}

pub fn prepare_job(game_id: &str, platform: &str) -> String {
    format!("prepare:{game_id}/{}", instance_id(platform))
}

pub fn game_job(game_id: &str, platform: &str) -> String {
    format!("game:{game_id}/{}", instance_id(platform))
}

#[derive(Default)]
pub struct Store {
    pub installations: Vec<InstallationView>,
    /// Progress of the running jobs, by job key.
    pub progress: HashMap<String, Progress>,
    /// The tasks a running step has reported, by job key, in the order they started.
    pub tasks: HashMap<String, Vec<Task>>,
    /// The preparation stopped after its verification: the discs are not the tested ones and the
    /// player is asked to go on. Game id and console.
    pub confirmation: Option<(String, String)>,
    pub status: Option<Status>,
    /// What choosing a file said (kept, same file, refused): shown by the settings.
    pub input_notice: Option<Status>,
    pub log: Option<String>,
    pub failure: Option<Failure>,
    pub diagnostic: Option<Diagnostic>,
    /// The file left by a launcher panic at the previous run, offered by a banner.
    pub crash: Option<Created>,
    /// The newest release of each installed game's repository, by game id, once checked.
    latest: HashMap<String, String>,
    checking: HashSet<String>,
    /// The instances whose build is being checked, by preparation job key.
    checking_builds: HashSet<String>,
    /// The install and preparation jobs running. Events travel separately from the job's result,
    /// so one sent just before a job ended (a cancel) can arrive after it: without this it would
    /// bring a finished job back.
    running: HashSet<String>,
    /// When each game's update check may run again.
    due_at: HashMap<String, Instant>,
    /// The games started, to say which console a non-zero exit belongs to.
    started: HashMap<String, (String, String)>,
}

impl Store {
    pub fn installation_of(&self, game_id: &str) -> Option<&InstallationView> {
        self.installations.iter().find(|i| i.game_id == game_id)
    }

    pub fn instance_state(&self, game_id: &str, platform: &str) -> InstanceState {
        let id = instance_id(platform);
        self.installation_of(game_id)
            .and_then(|i| i.instances.iter().find(|i| i.id == id))
            .map_or(InstanceState::NotPrepared, |i| i.state)
    }

    /// Every file the game requires has a path saved for this console.
    pub fn files_chosen(&self, game_id: &str, platform: &str) -> bool {
        let Some(installation) = self.installation_of(game_id) else {
            return false;
        };
        let id = instance_id(platform);
        let chosen = installation.instances.iter().find(|i| i.id == id);
        installation
            .inputs
            .iter()
            .all(|input| input.optional || chosen.is_some_and(|c| c.inputs.contains_key(&input.id)))
    }

    /// The sidebar icon: download, settings once installed, play when an instance is ready.
    pub fn game_state(&self, game_id: &str) -> GameState {
        match self.installation_of(game_id) {
            None => GameState::NotInstalled,
            Some(i) if i.instances.iter().any(|i| i.state == InstanceState::Ready) => {
                GameState::Ready
            }
            Some(_) => GameState::Installed,
        }
    }

    pub fn is_running(&self, job: &str) -> bool {
        self.progress.contains_key(job)
    }

    /// The prepared instances to ask their release's check command about, as (game id, console,
    /// state shown now); the caller then reports each with [`Store::build_checked`]. The backend
    /// keeps the answers, so asking again costs nothing.
    pub fn start_build_checks(&mut self) -> Vec<(String, String, InstanceState)> {
        let mut due = Vec::new();
        for installation in self.installations.iter().filter(|i| i.checks_build) {
            for instance in &installation.instances {
                let job = prepare_job(&installation.game_id, &instance.platform);
                if instance.state != InstanceState::NotPrepared
                    && !self.running.contains(&job)
                    && self.checking_builds.insert(job)
                {
                    let game = installation.game_id.clone();
                    due.push((game, instance.platform.clone(), instance.state));
                }
            }
        }
        due
    }

    pub fn build_checked(&mut self, game_id: &str, platform: &str) {
        self.checking_builds.remove(&prepare_job(game_id, platform));
    }

    /// Whether to ask GitHub for the newest release of an installed game now; the caller then
    /// reports with [`Store::update_checked`].
    pub fn start_update_check(&mut self, game_id: &str, now: Instant) -> bool {
        if self.checking.contains(game_id)
            || self.installation_of(game_id).is_none()
            || self.due_at.get(game_id).is_some_and(|&due| now < due)
        {
            return false;
        }
        self.checking.insert(game_id.to_string());
        true
    }

    pub fn update_checked(&mut self, game_id: &str, newest: Result<String, String>, now: Instant) {
        self.checking.remove(game_id);
        let wait = match newest {
            Ok(tag) => {
                self.latest.insert(game_id.to_string(), tag);
                UPDATE_CHECK
            }
            Err(_) => UPDATE_RETRY, // offline or limited by GitHub
        };
        self.due_at.insert(game_id.to_string(), now + wait);
    }

    /// The release to update to, when the installed one isn't the newest.
    pub fn update_available(&self, game_id: &str) -> Option<&str> {
        let installed = &self.installation_of(game_id)?.tag;
        self.latest
            .get(game_id)
            .filter(|newest| *newest != installed)
            .map(String::as_str)
    }

    /// An install or a preparation starts.
    pub fn begin(&mut self, job: &str, doing: String) {
        self.progress.insert(
            job.to_string(),
            Progress {
                fraction: None,
                message: doing,
            },
        );
        self.tasks.remove(job);
        self.confirmation = None;
        self.status = None;
        self.failure = None;
        self.log = None;
        self.running.insert(job.to_string());
    }

    /// The job `begin` started ended: `result` is what to tell on success, else why it failed.
    pub fn finish(
        &mut self,
        job: &str,
        game_id: &str,
        platform: Option<&str>,
        result: Result<String, String>,
    ) {
        self.running.remove(job);
        self.progress.remove(job);
        self.tasks.remove(job);
        self.status = Some(match result {
            Ok(text) => Status::new(Tone::Success, text),
            Err(error) if error == CANCELLED => {
                Status::new(Tone::Info, t("shell.library.cancelled"))
            }
            Err(error) if error == NEEDS_CONFIRMATION && platform.is_some() => {
                self.confirmation =
                    platform.map(|platform| (game_id.to_string(), platform.to_string()));
                self.status = None;
                return;
            }
            Err(error) => {
                self.failure = Some(Failure {
                    context: if job.starts_with("install:") {
                        Kind::Install
                    } else {
                        Kind::Prepare
                    },
                    game_id: game_id.to_string(),
                    platform: platform.map(str::to_string),
                    error: error.clone(),
                });
                Status::new(Tone::Error, error)
            }
        });
    }

    /// The player doesn't go on with untested discs: nothing more is built.
    pub fn decline(&mut self) {
        self.confirmation = None;
        self.status = Some(Status::new(Tone::Info, t("shell.library.cancelled")));
    }

    pub fn apply_progress(&mut self, event: ProgressEvent) {
        if !self.running.contains(&event.job) {
            return;
        }
        match event.stage {
            Some(stage) => self.apply_stage(event.job, stage),
            None => {
                self.progress.insert(
                    event.job,
                    Progress {
                        fraction: event.fraction,
                        message: event.message,
                    },
                );
            }
        }
    }

    /// Applies one `stage-*` line of a running step to the list of its tasks.
    fn apply_stage(&mut self, job: String, stage: Stage) {
        let list = self.tasks.entry(job).or_default();
        if let StageEvent::Start {
            index,
            count,
            title,
        } = stage.event
        {
            let task = Task {
                id: stage.id,
                title,
                index,
                count,
                state: TaskState::Running,
                fraction: None,
                text: String::new(),
                seconds: None,
            };
            match list.iter_mut().find(|t| t.id == task.id) {
                Some(existing) => *existing = task,
                None => list.push(task),
            }
            return;
        }
        let Some(task) = list.iter_mut().find(|t| t.id == stage.id) else {
            return;
        };
        match stage.event {
            StageEvent::Progress { done, total, text } => {
                task.fraction = (total > 0).then(|| (done as f64 / total as f64).min(1.0));
                task.text = text;
            }
            StageEvent::End { status, seconds } => {
                task.state = match status.as_str() {
                    "skipped" => TaskState::Skipped,
                    "failed" => TaskState::Failed,
                    "cancelled" => TaskState::Cancelled,
                    _ => TaskState::Ok,
                };
                if task.state == TaskState::Ok {
                    task.fraction = Some(1.0);
                }
                task.seconds = Some(seconds);
            }
            StageEvent::Start { .. } => unreachable!("handled above"),
        }
    }

    /// A game is being started.
    pub fn starting(&mut self, game_id: &str, platform: &str, game: &str) {
        let job = game_job(game_id, platform);
        self.progress.insert(
            job.clone(),
            Progress {
                fraction: None,
                message: tf("shell.library.runningProgress", &[("game", game)]),
            },
        );
        self.status = Some(Status::new(
            Tone::Info,
            tf("shell.library.running", &[("game", game)]),
        ));
        self.failure = None;
        self.started
            .insert(job, (game_id.to_string(), platform.to_string()));
    }

    pub fn start_failed(&mut self, game_id: &str, platform: &str, error: String) {
        self.progress.remove(&game_job(game_id, platform));
        self.status = Some(Status::new(Tone::Error, error.clone()));
        self.failure = Some(Failure {
            context: Kind::Game,
            game_id: game_id.to_string(),
            platform: Some(platform.to_string()),
            error,
        });
    }

    pub fn game_exited(&mut self, job: &str, code: Option<i32>) {
        self.progress.remove(job);
        let failed = code.filter(|&code| code != 0);
        self.failure = failed.and_then(|code| {
            let (game_id, platform) = self.started.get(job)?;
            Some(Failure {
                context: Kind::Game,
                game_id: game_id.clone(),
                platform: Some(platform.clone()),
                error: tf("shell.library.exitCode", &[("code", &code.to_string())]),
            })
        });
        self.status = Some(match failed {
            Some(code) => Status::new(
                Tone::Error,
                tf(
                    "shell.library.exitCodeCheckLog",
                    &[("code", &code.to_string())],
                ),
            ),
            None => Status::new(Tone::Info, t("shell.library.closed")),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library::InstanceView;

    fn stage(job: &str, id: &str, event: StageEvent) -> ProgressEvent {
        ProgressEvent {
            job: job.into(),
            fraction: None,
            message: String::new(),
            stage: Some(Stage {
                id: id.into(),
                event,
            }),
        }
    }

    fn installation(tag: &str) -> InstallationView {
        InstallationView {
            game_id: "tos".into(),
            repository: "a/b".into(),
            tag: tag.into(),
            inputs: Vec::new(),
            prepare_label: None,
            can_prepare: true,
            keeps_copy: false,
            checks_build: false,
            instances: Vec::new(),
        }
    }

    #[test]
    fn only_prepared_builds_of_a_release_with_a_check_are_asked_about_once_at_a_time() {
        let instance = |platform: &str, state| InstanceView {
            id: instance_id(platform),
            platform: platform.into(),
            state,
            inputs: Default::default(),
        };
        let mut checked = installation("v1");
        checked.checks_build = true;
        checked.instances = vec![
            instance("GameCube", InstanceState::Ready),
            instance("PS1", InstanceState::NotPrepared),
            instance("PSP", InstanceState::NeedsRebuild),
        ];
        let mut store = Store {
            installations: vec![checked],
            ..Store::default()
        };
        store.begin(&prepare_job("tos", "PSP"), "Building".into());
        let gamecube = (
            "tos".to_string(),
            "GameCube".to_string(),
            InstanceState::Ready,
        );
        assert_eq!(store.start_build_checks(), vec![gamecube.clone()]);
        assert!(store.start_build_checks().is_empty());
        store.build_checked("tos", "GameCube");
        assert_eq!(store.start_build_checks(), vec![gamecube]);
    }

    #[test]
    fn a_step_s_tasks_follow_its_stage_lines() {
        let mut store = Store::default();
        let job = "prepare:tos/gamecube";
        store.begin(job, "Building".into());
        let start = StageEvent::Start {
            index: 1,
            count: 2,
            title: "Copy".into(),
        };
        store.apply_progress(stage(job, "copy", start));
        let progress = StageEvent::Progress {
            done: 1,
            total: 4,
            text: "disc 1".into(),
        };
        store.apply_progress(stage(job, "copy", progress));
        assert_eq!(store.tasks[job][0].fraction, Some(0.25));
        assert_eq!(store.tasks[job][0].state, TaskState::Running);
        let end = StageEvent::End {
            status: "ok".into(),
            seconds: 3.0,
        };
        store.apply_progress(stage(job, "copy", end));
        assert_eq!(store.tasks[job][0].state, TaskState::Ok);
        assert_eq!(store.tasks[job][0].fraction, Some(1.0));
    }

    #[test]
    fn an_event_that_arrives_after_its_job_ended_is_dropped() {
        let mut store = Store::default();
        let job = "install:tos";
        store.begin(job, "Looking".into());
        store.finish(job, "tos", None, Err(CANCELLED.into()));
        store.apply_progress(ProgressEvent {
            job: job.into(),
            fraction: Some(0.5),
            message: "late".into(),
            stage: None,
        });
        assert!(!store.is_running(job));
        assert_eq!(store.status.as_ref().unwrap().tone, Tone::Info);
        assert!(store.failure.is_none());
    }

    #[test]
    fn a_failure_offers_a_report_and_a_confirmation_asks_instead() {
        let mut store = Store::default();
        let job = prepare_job("tos", "GameCube");
        store.begin(&job, "Building".into());
        store.finish(&job, "tos", Some("GameCube"), Err("boom".into()));
        let failure = store.failure.as_ref().unwrap();
        assert_eq!(failure.context, Kind::Prepare);
        assert_eq!(failure.platform.as_deref(), Some("GameCube"));

        store.begin(&job, "Building".into());
        store.finish(
            &job,
            "tos",
            Some("GameCube"),
            Err(NEEDS_CONFIRMATION.into()),
        );
        assert_eq!(store.confirmation, Some(("tos".into(), "GameCube".into())));
        assert!(store.status.is_none() && store.failure.is_none());
    }

    #[test]
    fn a_game_that_exits_with_an_error_can_be_reported() {
        let mut store = Store::default();
        store.starting("tos", "GameCube", "Tales of Symphonia");
        store.game_exited("game:tos/gamecube", Some(3));
        assert_eq!(store.status.as_ref().unwrap().tone, Tone::Error);
        assert_eq!(store.failure.as_ref().unwrap().context, Kind::Game);

        store.starting("tos", "GameCube", "Tales of Symphonia");
        store.game_exited("game:tos/gamecube", Some(0));
        assert_eq!(store.status.as_ref().unwrap().tone, Tone::Info);
        assert!(store.failure.is_none());
    }

    #[test]
    fn update_checks_are_spaced_out_and_sooner_after_a_failure() {
        let mut store = Store::default();
        let now = Instant::now();
        assert!(!store.start_update_check("tos", now), "not installed");
        store.installations = vec![installation("v1")];
        assert!(store.start_update_check("tos", now));
        assert!(!store.start_update_check("tos", now), "already running");
        store.update_checked("tos", Err("offline".into()), now);
        assert!(!store.start_update_check("tos", now));
        assert!(store.start_update_check("tos", now + UPDATE_RETRY));
        store.update_checked("tos", Ok("v2".into()), now);
        assert!(!store.start_update_check("tos", now + UPDATE_RETRY));
        assert_eq!(store.update_available("tos"), Some("v2"));
        store.installations = vec![installation("v2")];
        assert_eq!(store.update_available("tos"), None);
    }
}
