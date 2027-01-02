//! Running a release's `prepare` and `start` commands.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::settings::manifest::Manifest;
use crate::settings::Instance;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    /// 0 to 1, when the step reports one.
    pub fraction: Option<f64>,
    pub message: String,
    /// A line of the step's own list of tasks (`stage-start`, `stage-progress`, `stage-end`).
    pub stage: Option<Stage>,
    /// A `release` or `warn` line of the step: told to the player, never blocking.
    pub notice: Option<Notice>,
}

/// The release the step found the player's files to be (`release gqsf alpha Tales of Symphonia (France)`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseFound {
    pub id: String,
    /// `stable`, `beta`, `alpha` or `unsupported`, as the step says it.
    pub status: String,
    pub title: String,
}

/// What a step tells the player about their files, besides its progress.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    Release(ReleaseFound),
    /// `warn The disc 2 is not a verified dump`
    Warn {
        text: String,
    },
}

/// One task of the step's list, as the step reports it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stage {
    pub id: String,
    #[serde(flatten)]
    pub event: StageEvent,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "lowercase")]
pub enum StageEvent {
    /// `stage-start extract 2/5 Copying the game files`
    Start {
        index: u32,
        count: u32,
        title: String,
    },
    /// `stage-progress extract 734003200/2919956480 Copying the files of disc 1`
    Progress { done: u64, total: u64, text: String },
    /// `stage-end extract ok 41.3` (`ok`, `skipped`, `failed` or `cancelled`, then the seconds)
    End { status: String, seconds: f64 },
}

/// What a command line's placeholders are filled from.
pub struct Context<'a> {
    pub location: &'a Instance,
    pub manifest: &'a Manifest,
    /// The player's files by input id.
    pub inputs: &'a BTreeMap<String, PathBuf>,
    /// A rebuild from what a previous run kept: the player's copy isn't passed.
    pub without_copy: bool,
}

/// Fills in one argument or value. `None` means the argument is left out: it names an optional
/// file the player didn't give, or a copy the rebuild doesn't need.
pub fn expand(template: &str, ctx: &Context) -> Result<Option<String>, String> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("{input:") {
        out.push_str(&ctx.location.expand_text(&rest[..start])?);
        let after = &rest[start + "{input:".len()..];
        let end = after
            .find('}')
            .ok_or_else(|| format!("`{template}` has an unclosed placeholder"))?;
        let id = &after[..end];
        let input = ctx
            .manifest
            .inputs
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| format!("`{template}` refers to the unknown input `{id}`"))?;
        if ctx.without_copy && input.is_copy() {
            return Ok(None);
        }
        match ctx.inputs.get(id) {
            Some(path) => out.push_str(&path.to_string_lossy()),
            None if input.optional => return Ok(None),
            None => {
                let what = input.label.as_deref().unwrap_or(id);
                return Err(format!("Missing file: {what}."));
            }
        }
        rest = &after[end + 1..];
    }
    out.push_str(&ctx.location.expand_text(rest)?);
    Ok(Some(out))
}

pub fn expand_all(templates: &[String], ctx: &Context) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for template in templates {
        if let Some(arg) = expand(template, ctx)? {
            out.push(arg);
        }
    }
    Ok(out)
}

/// The first program of the list that exists in the release.
pub fn find_program(location: &Instance, programs: &[String]) -> Result<PathBuf, String> {
    for program in programs {
        let path = location.resolve(program)?;
        let path = if path.is_absolute() {
            path
        } else {
            location.install.join(path)
        };
        if path.is_file() {
            return Ok(path);
        }
    }
    Err(format!(
        "This release has none of the programs it names ({}).",
        programs.join(", ")
    ))
}

pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// How to ask the program to stop, when its manifest says it can; without it, it is killed.
    pub cancel_file: Option<CancelFile>,
}

/// The file whose appearance tells a step to stop, and how long it then has to end by itself.
pub struct CancelFile {
    pub path: PathBuf,
    pub grace: Duration,
}

/// Long enough to stop the compiler and remove what was half written.
const CANCEL_GRACE: Duration = Duration::from_secs(30);
/// A check reads what was built (and may first unpack the release's tools): longer is a hang.
const CHECK_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Exit status of a check command for a build that has to be made again.
const CHECK_STALE: i32 = 10;
const CANCEL_PLACEHOLDER: &str = "{cancel_file}";

impl Launch {
    /// Adds a `prepare.cancel_args` to the command line, `{cancel_file}` naming `path`. A manifest
    /// without them leaves the step to be killed on cancel.
    pub fn cancellable(
        mut self,
        location: &Instance,
        cancel_args: &[String],
        path: PathBuf,
    ) -> Result<Launch, String> {
        if cancel_args.is_empty() {
            return Ok(self);
        }
        for template in cancel_args {
            let pieces = template
                .split(CANCEL_PLACEHOLDER)
                .map(|piece| location.expand_text(piece))
                .collect::<Result<Vec<_>, _>>()?;
            self.args.push(pieces.join(&path.to_string_lossy()));
        }
        self.cancel_file = Some(CancelFile {
            path,
            grace: CANCEL_GRACE,
        });
        Ok(self)
    }
}

/// Program, arguments and environment of a `start` or `prepare` entry, with the variables every
/// game the launcher runs gets.
pub fn build(
    ctx: &Context,
    program: &[String],
    args: &[String],
    env: &BTreeMap<String, String>,
    launcher_version: &str,
) -> Result<Launch, String> {
    let mut vars = vec![
        ("RECOMPLAUNCHER".to_string(), "1".to_string()),
        (
            "RECOMPLAUNCHER_VERSION".to_string(),
            launcher_version.to_string(),
        ),
        ("RECOMPLAUNCHER_MODE".to_string(), "desktop".to_string()),
        (
            "RECOMPLAUNCHER_DATA".to_string(),
            ctx.location.data.to_string_lossy().into_owned(),
        ),
    ];
    for (name, template) in env {
        if let Some(value) = expand(template, ctx)? {
            vars.push((name.clone(), value));
        }
    }
    Ok(Launch {
        program: find_program(ctx.location, program)?,
        args: expand_all(args, ctx)?,
        env: vars,
        cancel_file: None,
    })
}

#[derive(Debug, PartialEq)]
pub enum RunError {
    Cancelled,
    Failed(String),
}

/// `progress 0.4 Unpacking menu art`
pub fn parse_progress(line: &str) -> Option<Progress> {
    let rest = line.trim().strip_prefix("progress ")?;
    let (number, message) = rest.split_once(' ').unwrap_or((rest, ""));
    let fraction: f64 = number.parse().ok()?;
    Some(Progress {
        fraction: Some(fraction.clamp(0.0, 1.0)),
        message: message.trim().to_string(),
        ..Progress::default()
    })
}

/// `a/b` as two numbers.
fn ratio<T: std::str::FromStr>(text: &str) -> Option<(T, T)> {
    let (a, b) = text.split_once('/')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// The task lines of a step that reports a list of tasks:
/// `stage-start <id> <i>/<n> <title>`, `stage-progress <id> <done>/<total> <text>`,
/// `stage-end <id> <status> <seconds>`.
pub fn parse_stage(line: &str) -> Option<Progress> {
    let line = line.trim();
    let (kind, rest) = line.split_once(' ')?;
    let (id, rest) = rest.split_once(' ')?;
    let (second, text) = rest.split_once(' ').unwrap_or((rest, ""));
    let event = match kind {
        "stage-start" => {
            let (index, count) = ratio(second)?;
            StageEvent::Start {
                index,
                count,
                title: text.trim().to_string(),
            }
        }
        "stage-progress" => {
            let (done, total) = ratio(second)?;
            StageEvent::Progress {
                done,
                total,
                text: text.trim().to_string(),
            }
        }
        "stage-end" => StageEvent::End {
            status: second.to_string(),
            seconds: text.trim().parse().ok()?,
        },
        _ => return None,
    };
    Some(Progress {
        stage: Some(Stage {
            id: id.to_string(),
            event,
        }),
        ..Progress::default()
    })
}

/// `release <id> <status> <title>` and `warn <text>`: what the step found about the player's files.
pub fn parse_notice(line: &str) -> Option<Progress> {
    let line = line.trim();
    let (kind, rest) = line.split_once(' ')?;
    let notice = match kind {
        "release" => {
            let (id, rest) = rest.trim_start().split_once(' ')?;
            let (status, title) = rest
                .trim_start()
                .split_once(' ')
                .unwrap_or((rest.trim(), ""));
            let title = title.trim();
            Notice::Release(ReleaseFound {
                id: id.to_string(),
                status: status.to_string(),
                title: if title.is_empty() { id } else { title }.to_string(),
            })
        }
        "warn" if !rest.trim().is_empty() => Notice::Warn {
            text: rest.trim().to_string(),
        },
        _ => return None,
    };
    Some(Progress {
        notice: Some(notice),
        ..Progress::default()
    })
}

/// What a line of a step's output reports, if anything.
pub fn parse_line(line: &str) -> Option<Progress> {
    parse_progress(line)
        .or_else(|| parse_stage(line))
        .or_else(|| parse_notice(line))
}

/// `result failed 3 This disc is not a known dump`: the step's own explanation of a failure.
/// Returns the text of a `failed` result line (the exit code is the process's).
pub fn parse_failure(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("result failed ")?;
    let (code, message) = rest.split_once(' ')?;
    code.parse::<i32>().ok()?;
    let message = message.trim();
    (!message.is_empty()).then(|| message.to_string())
}

fn pump(mut reader: impl Read, tx: mpsc::Sender<String>) {
    let mut reader = BufReader::new(&mut reader);
    let mut line = Vec::new();
    // Lossy on purpose: a program printing invalid UTF-8 must not stall on a full pipe.
    while matches!(reader.read_until(b'\n', &mut line), Ok(n) if n > 0) {
        if tx
            .send(String::from_utf8_lossy(&line).trim_end().to_string())
            .is_err()
        {
            return;
        }
        line.clear();
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    // SAFETY: killpg only signals the process group the child leads.
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .output();
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// How to give a program the environment the launcher itself was started with, before an AppImage's
/// `AppRun` put the bundle in front: `(name, None)` removes a variable, `(name, Some(value))` sets
/// it. Every entry of a variable that lives inside `appdir` goes (`PATH`, `LD_LIBRARY_PATH`,
/// `PYTHONPATH`, `XDG_DATA_DIRS`, ...); a variable left with no entry is removed (`PYTHONHOME`,
/// `GTK_PATH`, ...). Without it a game's `python3` finds the bundle's empty `PYTHONHOME` and the
/// player's `prepare` says no Python is installed.
fn outside_bundle(
    vars: impl IntoIterator<Item = (String, String)>,
    appdir: &str,
) -> Vec<(String, Option<String>)> {
    let appdir = appdir.trim_end_matches('/');
    if appdir.is_empty() {
        return Vec::new();
    }
    let mut changes = Vec::new();
    for (name, value) in vars {
        if !value.contains(appdir) {
            continue;
        }
        let kept: Vec<&str> = value
            .split(':')
            .filter(|entry| !entry.is_empty() && !entry.starts_with(appdir))
            .collect();
        let rest = (!kept.is_empty()).then(|| kept.join(":"));
        if rest.as_deref() != Some(value.as_str()) {
            changes.push((name, rest));
        }
    }
    changes
}

fn command(cmd: &Launch, cwd: &Path) -> Command {
    let mut process = Command::new(&cmd.program);
    if let Ok(appdir) = std::env::var("APPDIR") {
        for (name, value) in outside_bundle(std::env::vars(), &appdir) {
            match value {
                Some(value) => process.env(name, value),
                None => process.env_remove(name),
            };
        }
    }
    process
        .args(&cmd.args)
        .envs(cmd.env.iter().cloned())
        .current_dir(cwd)
        .stdin(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        process.process_group(0); // so cancelling can stop the compiler it started, too
    }
    process
}

fn log_line(log: &mut File, text: &str) {
    let _ = writeln!(log, "{text}");
}

/// Runs the step with no window, reporting its `progress` lines, until it ends or `cancel`
/// or `stop` is set. Everything it prints goes to `log`. `tmp` is emptied before and removed after.
pub fn run_prepare(
    cmd: &Launch,
    install: &Path,
    tmp: &Path,
    log_path: &Path,
    cancel: &AtomicBool,
    stop: &AtomicBool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(), RunError> {
    let (process, mut log) = scratch_step(cmd, install, tmp, log_path)?;
    let mut explained: Option<String> = None;
    let ran = run_to_end(
        process,
        cmd.cancel_file.as_ref(),
        &mut log,
        &|| cancel.load(Ordering::Relaxed) || stop.load(Ordering::Relaxed),
        &mut |line| {
            if let Some(why) = parse_failure(line) {
                explained = Some(why);
            }
            if let Some(progress) = parse_line(line) {
                on_progress(progress);
            }
        },
    );
    let result = ran.and_then(|status| {
        if status.success() {
            return Ok(());
        }
        let code = status.code().map_or("none".to_string(), |c| c.to_string());
        Err(RunError::Failed(match explained {
            Some(why) => format!(
                "The preparation failed: {why} (exit code {code}). The log has the details."
            ),
            None => format!("The preparation failed (exit code {code}). The log has the details."),
        }))
    });
    let _ = fs::remove_dir_all(tmp);
    match &result {
        Ok(()) => log_line(&mut log, "-- finished"),
        Err(RunError::Cancelled) => log_line(&mut log, "-- cancelled"),
        Err(RunError::Failed(m)) => log_line(&mut log, &format!("-- {m}")),
    }
    result
}

/// Runs a release's check command: `Some(true)` when the build is up to date (exit 0),
/// `Some(false)` when it has to be made again (exit 10), `None` when the check couldn't tell (any
/// other end, not started, `abort` set, or no answer in time).
pub fn run_check(
    cmd: &Launch,
    install: &Path,
    tmp: &Path,
    log_path: &Path,
    abort: &AtomicBool,
) -> Option<bool> {
    let (process, mut log) = scratch_step(cmd, install, tmp, log_path).ok()?;
    let started = Instant::now();
    let ran = run_to_end(
        process,
        cmd.cancel_file.as_ref(),
        &mut log,
        &|| abort.load(Ordering::Relaxed) || started.elapsed() > CHECK_TIMEOUT,
        &mut |_| {},
    );
    let _ = fs::remove_dir_all(tmp);
    let verdict = match &ran {
        Ok(status) => match status.code() {
            Some(0) => Some(true),
            Some(CHECK_STALE) => Some(false),
            _ => None,
        },
        Err(_) => None,
    };
    let end = match (verdict, ran) {
        (Some(true), _) => "up to date".to_string(),
        (Some(false), _) => "needs rebuild".to_string(),
        (None, Ok(status)) => format!("the check failed ({status})"),
        (None, Err(RunError::Cancelled)) => "stopped".to_string(),
        (None, Err(RunError::Failed(message))) => message,
    };
    log_line(&mut log, &format!("-- {end}"));
    verdict
}

/// The process and the log of a step that runs with no window: its scratch `TMPDIR` is emptied.
fn scratch_step(
    cmd: &Launch,
    install: &Path,
    tmp: &Path,
    log_path: &Path,
) -> Result<(Command, File), RunError> {
    let fail = |m: String| RunError::Failed(m);
    let _ = fs::remove_dir_all(tmp);
    fs::create_dir_all(tmp).map_err(|e| fail(format!("Can't create {}: {e}", tmp.display())))?;
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| fail(format!("Can't create {}: {e}", parent.display())))?;
    }
    let mut log = File::create(log_path)
        .map_err(|e| fail(format!("Can't write {}: {e}", log_path.display())))?;
    log_line(
        &mut log,
        &format!("$ {} {}", cmd.program.display(), cmd.args.join(" ")),
    );
    let mut process = command(cmd, install);
    for name in ["TMPDIR", "TEMP", "TMP"] {
        process.env(name, tmp);
    }
    Ok((process, log))
}

/// Starts a process, trying again for a moment when its program file is still "busy" (ETXTBSY on
/// Unix). A file just written is briefly held open for writing by a process that another thread
/// forked at the same moment, so running it fails until that child has executed its own program.
fn spawn_retrying(command: &mut Command) -> std::io::Result<Child> {
    let mut attempts = 0;
    loop {
        match command.spawn() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy && attempts < 20 => {
                attempts += 1;
                thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// Runs the process to its end, its output going to `log` and `on_line`. Once `cancelled` says
/// so, it is stopped: asked to through `cancel_file` when there is one, and killed with what it
/// started when there is none or it hasn't ended in time.
fn run_to_end(
    mut process: Command,
    cancel_file: Option<&CancelFile>,
    log: &mut File,
    cancelled: &dyn Fn() -> bool,
    on_line: &mut dyn FnMut(&str),
) -> Result<ExitStatus, RunError> {
    // The step refuses to start when the file is already there (left by a launcher that was killed).
    if let Some(file) = cancel_file {
        let _ = fs::remove_file(&file.path);
    }
    process.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = spawn_retrying(&mut process)
        .map_err(|e| RunError::Failed(format!("Can't start the preparation: {e}")))?;
    let (tx, rx) = mpsc::channel();
    if let Some(out) = child.stdout.take() {
        let tx = tx.clone();
        thread::spawn(move || pump(out, tx));
    }
    if let Some(err) = child.stderr.take() {
        let tx = tx.clone();
        thread::spawn(move || pump(err, tx));
    }
    drop(tx);

    let mut handle = |line: String, log: &mut File| {
        log_line(log, &line);
        on_line(&line);
    };
    // Set once the step was asked to stop: when it is killed if it is still there.
    let mut kill_at: Option<Instant> = None;
    loop {
        if kill_at.is_none() && cancelled() {
            match cancel_file.filter(|file| File::create(&file.path).is_ok()) {
                Some(file) => kill_at = Some(Instant::now() + file.grace),
                None => {
                    kill_at = Some(Instant::now());
                }
            }
        }
        if kill_at.is_some_and(|at| Instant::now() >= at) {
            break;
        }
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => handle(line, log),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // The program is gone but something it started still holds the pipes.
                if matches!(child.try_wait(), Ok(Some(_))) {
                    while let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
                        handle(line, log);
                    }
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                // It closed its output; it may still be running.
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let result = if kill_at.is_some() {
        kill_tree(&mut child);
        Err(RunError::Cancelled)
    } else {
        child.wait().map_err(|e| RunError::Failed(e.to_string()))
    };
    if let Some(file) = cancel_file {
        let _ = fs::remove_file(&file.path);
    }
    result
}

/// Starts the game with its output going to `log_path`.
pub fn spawn_game(cmd: &Launch, install: &Path, log_path: &Path) -> Result<Child, String> {
    if let Some(parent) = log_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Can't create {}: {e}", parent.display()))?;
    }
    let mut log =
        File::create(log_path).map_err(|e| format!("Can't write {}: {e}", log_path.display()))?;
    log_line(
        &mut log,
        &format!("$ {} {}", cmd.program.display(), cmd.args.join(" ")),
    );
    let out = log.try_clone().map_err(|e| e.to_string())?;
    let err = log.try_clone().map_err(|e| e.to_string())?;
    spawn_retrying(
        command(cmd, install)
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err)),
    )
    .map_err(|e| format!("Can't start the game: {e}"))
}

/// Adds a line to a log (used when the game ends).
pub fn append_log(path: &Path, text: &str) {
    if let Ok(mut log) = OpenOptions::new().append(true).open(path) {
        log_line(&mut log, text);
    }
}

/// How much of the end of a log is read: a game can write a lot, and the live log reads it every second.
const TAIL_WINDOW: u64 = 1024 * 1024;

/// The last `max_lines` lines of a log, or nothing if it doesn't exist. A game's output isn't always
/// UTF-8 (a Shift-JIS message, say): it is shown with replacement characters, never dropped.
pub fn tail(path: &Path, max_lines: usize) -> String {
    let Ok(mut file) = File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map_or(0, |m| m.len());
    let start = length.saturating_sub(TAIL_WINDOW);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_err() || file.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = text.lines().collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // the window starts inside a line
    }
    lines[lines.len().saturating_sub(max_lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_does_not_inherit_the_appimage_bundle() {
        let appdir = "/tmp/.mount_abc123";
        let vars = [
            ("PYTHONHOME", "/tmp/.mount_abc123/usr/"),
            ("PYTHONPATH", "/tmp/.mount_abc123/usr/share/pyshared/:"),
            ("GTK_PATH", "/tmp/.mount_abc123//usr/lib/gtk-3.0"),
            (
                "PATH",
                "/tmp/.mount_abc123/usr/bin/:/tmp/.mount_abc123/bin/:/home/me/.cargo/bin:/usr/bin",
            ),
            (
                "LD_LIBRARY_PATH",
                "/tmp/.mount_abc123/usr/lib/:/tmp/.mount_abc123/lib64/:",
            ),
            ("HOME", "/home/me"),
            ("TOP_PYTHON", "/opt/python/bin/python3"),
        ]
        .map(|(n, v)| (n.to_string(), v.to_string()));
        let mut changes = outside_bundle(vars, appdir);
        changes.sort();
        let change = |name: &str, value: Option<&str>| (name.to_string(), value.map(String::from));
        assert_eq!(
            changes,
            vec![
                change("GTK_PATH", None),
                change("LD_LIBRARY_PATH", None),
                change("PATH", Some("/home/me/.cargo/bin:/usr/bin")),
                change("PYTHONHOME", None),
                change("PYTHONPATH", None),
            ]
        );
        assert!(outside_bundle([("PATH".to_string(), "/usr/bin".to_string())], "").is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_step_that_ignores_its_cancel_file_is_killed_after_the_grace_time() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("cancel");
        let file = CancelFile {
            path: path.clone(),
            grace: Duration::from_millis(300),
        };
        let mut process = Command::new("sleep");
        process.arg("60");
        std::os::unix::process::CommandExt::process_group(&mut process, 0);
        let mut log = File::create(dir.path().join("l.log")).unwrap();
        let started = Instant::now();
        let ran = run_to_end(process, Some(&file), &mut log, &|| true, &mut |_| {});
        assert!(matches!(ran, Err(RunError::Cancelled)));
        assert!(started.elapsed() >= file.grace && started.elapsed() < Duration::from_secs(30));
        assert!(!path.exists());
    }

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress("progress 0.4 Unpacking menu art"),
            Some(Progress {
                fraction: Some(0.4),
                message: "Unpacking menu art".into(),
                ..Progress::default()
            })
        );
        assert_eq!(
            parse_progress("progress 7 big").unwrap().fraction,
            Some(1.0)
        );
        assert_eq!(parse_progress("progress -1").unwrap().fraction, Some(0.0));
        assert_eq!(parse_progress("progress 0.5").unwrap().message, "");
        assert_eq!(parse_progress("progress soon"), None);
        assert_eq!(parse_progress("compiling progress 0.5"), None);
    }

    #[test]
    fn parses_the_task_lines_of_a_step() {
        let stage = |line| parse_line(line).and_then(|p| p.stage);
        assert_eq!(
            stage("stage-start extract 2/5 Copying the game files from the discs"),
            Some(Stage {
                id: "extract".into(),
                event: StageEvent::Start {
                    index: 2,
                    count: 5,
                    title: "Copying the game files from the discs".into()
                }
            })
        );
        assert_eq!(
            stage("stage-progress compile 12/37 Compiling the game (12/37 files)"),
            Some(Stage {
                id: "compile".into(),
                event: StageEvent::Progress {
                    done: 12,
                    total: 37,
                    text: "Compiling the game (12/37 files)".into()
                }
            })
        );
        assert_eq!(
            stage("stage-end verify ok 36.6"),
            Some(Stage {
                id: "verify".into(),
                event: StageEvent::End {
                    status: "ok".into(),
                    seconds: 36.6
                }
            })
        );
        // A task line carries no overall fraction: it must not reset the bar.
        assert_eq!(
            parse_line("stage-end verify ok 1.0").unwrap().fraction,
            None
        );
        assert_eq!(parse_line("stage-start extract soon x"), None);
        assert_eq!(parse_line("stage-end verify ok slowly"), None);
    }

    #[test]
    fn parses_the_release_and_warning_lines_of_a_step() {
        let notice = |line| parse_line(line).and_then(|p| p.notice);
        assert_eq!(
            notice("release gqsf alpha Tales of Symphonia (France)"),
            Some(Notice::Release(ReleaseFound {
                id: "gqsf".into(),
                status: "alpha".into(),
                title: "Tales of Symphonia (France)".into()
            }))
        );
        // No title: the id stands in for it.
        assert_eq!(
            notice("release gqsf unsupported"),
            Some(Notice::Release(ReleaseFound {
                id: "gqsf".into(),
                status: "unsupported".into(),
                title: "gqsf".into()
            }))
        );
        assert_eq!(
            notice("warn  Disc 2 is not a verified dump "),
            Some(Notice::Warn {
                text: "Disc 2 is not a verified dump".into()
            })
        );
        assert_eq!(notice("warn"), None);
        assert_eq!(notice("warn   "), None);
        assert_eq!(notice("release gqsf"), None);
        assert_eq!(notice("a warn b"), None);
        // Notices carry no fraction: they must not move the bar.
        assert_eq!(parse_line("warn x").unwrap().fraction, None);
    }

    #[test]
    fn parses_a_failed_result_line() {
        assert_eq!(
            parse_failure("result failed 3 this disc is not a known dump"),
            Some("this disc is not a known dump".into())
        );
        assert_eq!(parse_failure("result ready 0 the game is prepared"), None);
        assert_eq!(parse_failure("result failed 3"), None);
        assert_eq!(parse_failure("result failed x oops"), None);
    }

    #[test]
    fn keeps_the_last_lines_of_a_log() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("l.log");
        fs::write(&path, "a\nb\nc\nd\n").unwrap();
        assert_eq!(tail(&path, 2), "c\nd");
        assert_eq!(tail(&path, 10), "a\nb\nc\nd");
        assert_eq!(tail(&dir.path().join("none.log"), 3), "");
    }

    #[test]
    fn a_log_that_is_not_utf8_is_still_shown() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("game.log");
        let mut text = b"before\nMusyX ".to_vec();
        text.extend_from_slice(&[0x82, 0xc5, 0x83, 0x4f]); // Shift-JIS, as a game wrote it
        text.extend_from_slice(b"\nafter\n");
        fs::write(&path, text).unwrap();
        let shown = tail(&path, 10);
        assert!(shown.starts_with("before\nMusyX "), "{shown}");
        assert!(shown.ends_with("\nafter"), "{shown}");
    }

    #[test]
    fn only_the_end_of_a_huge_log_is_read_and_its_cut_first_line_is_dropped() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("big.log");
        let line = "x".repeat(99) + "\n";
        fs::write(&path, line.repeat(20_000) + "last\n").unwrap(); // about 2 MB
        let shown = tail(&path, 3);
        assert_eq!(
            shown,
            format!("{}\n{}\nlast", "x".repeat(99), "x".repeat(99))
        );
        assert!(tail(&path, 100_000).lines().count() < 20_001);
    }
}
