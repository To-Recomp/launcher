//! The operations the screens ask for. Each one blocks: run it off the UI thread.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::library::{
    self, Checks, Env, InstallationView, InstanceView, Jobs, LibraryRoot, ProgressEvent,
    ReleaseNote, RepositoryLicense,
};
use crate::paths::AppDirs;
use crate::settings::Location;

pub struct Backend {
    pub dirs: AppDirs,
    pub root: LibraryRoot,
    pub jobs: Jobs,
    checks: Checks,
}

impl Backend {
    pub fn new(dirs: AppDirs) -> Backend {
        let root = LibraryRoot::resolve(&dirs);
        Backend {
            dirs,
            root,
            jobs: Jobs::default(),
            checks: Checks::default(),
        }
    }

    fn env(&self) -> Result<Env, String> {
        let mut env = Env::of(&self.dirs, &self.root)?;
        env.checks = self.checks.clone();
        Ok(env)
    }

    pub fn snapshot(&self) -> Result<Vec<InstallationView>, String> {
        Ok(library::snapshot(&self.env()?))
    }

    pub fn install_game(
        &self,
        game_id: &str,
        repository: &str,
        emit: &mut dyn FnMut(ProgressEvent),
    ) -> Result<InstallationView, String> {
        let env = self.env()?;
        let key = format!("install:{game_id}");
        let guard = self.jobs.begin(&key)?;
        library::install(&env, game_id, repository, &guard.cancel, &mut |p| {
            emit(ProgressEvent::of(&key, p))
        })
    }

    /// The latest releases of a game's repository, for the home page.
    pub fn game_releases(&self, repository: &str) -> Result<Vec<ReleaseNote>, String> {
        let env = self.env()?;
        library::recent_releases(&env.api, repository, 3, &env.cache, false)
    }

    /// The license of a game's repository, for its About page.
    pub fn game_license(&self, repository: &str) -> Result<Option<RepositoryLicense>, String> {
        let env = self.env()?;
        library::repository_license(&env.api, repository, &env.cache)
    }

    /// The release an install would fetch now (the newest one with a build for this OS). It reads
    /// the same cached GitHub listing as the home page's notes.
    pub fn latest_release_tag(&self, repository: &str) -> Result<String, String> {
        let env = self.env()?;
        library::latest_release(&env.api, repository, env.os, &env.cache, false)
            .map(|release| release.tag)
    }

    /// Remembers another file for one input of an instance, without preparing it.
    pub fn set_instance_input(
        &self,
        game_id: &str,
        platform: &str,
        input_id: &str,
        path: PathBuf,
    ) -> Result<InstanceView, String> {
        let env = self.env()?;
        // Not while a preparation or the game runs on this instance: they read these files.
        let instance = library::instance_id(platform);
        let _preparing = self.jobs.begin(&format!("prepare:{game_id}/{instance}"))?;
        let _playing = self.jobs.begin(&format!("game:{game_id}/{instance}"))?;
        library::set_input(&env, game_id, platform, input_id, path)
    }

    pub fn prepare_instance(
        &self,
        game_id: &str,
        platform: &str,
        inputs: BTreeMap<String, PathBuf>,
        acknowledged: bool,
        emit: &mut dyn FnMut(ProgressEvent),
    ) -> Result<InstanceView, String> {
        let env = self.env()?;
        let key = format!("prepare:{game_id}/{}", library::instance_id(platform));
        let guard = self.jobs.begin(&key)?;
        library::prepare(
            &env,
            game_id,
            platform,
            inputs,
            acknowledged,
            &guard.cancel,
            &mut |p| emit(ProgressEvent::of(&key, p)),
        )
    }

    /// Runs the release's check command on a prepared instance (at most once per release) and
    /// returns how it then stands.
    pub fn check_instance(&self, game_id: &str, platform: &str) -> Result<InstanceView, String> {
        library::check_instance(&self.env()?, game_id, platform)
    }

    /// Starts the game; `on_exit` hears its exit code.
    pub fn start_game(
        &self,
        game_id: &str,
        platform: &str,
        on_exit: impl FnOnce(Option<i32>) + Send + 'static,
    ) -> Result<(), String> {
        let env = self.env()?;
        let instance = library::instance_id(platform);
        let guard = self.jobs.begin(&format!("game:{game_id}/{instance}"))?;
        library::start(&env, game_id, platform, move |code| {
            on_exit(code);
            drop(guard); // the game can be started again
        })
    }

    pub fn delete_build(&self, game_id: &str, platform: &str) -> Result<(), String> {
        let env = self.env()?;
        let instance = library::instance_id(platform);
        // Neither a preparation nor the game may be running on it.
        let _preparing = self.jobs.begin(&format!("prepare:{game_id}/{instance}"))?;
        let _playing = self.jobs.begin(&format!("game:{game_id}/{instance}"))?;
        library::remove_build(&env, game_id, platform)
    }

    pub fn read_instance_log(
        &self,
        game_id: &str,
        platform: &str,
        kind: &str,
    ) -> Result<String, String> {
        library::read_log(&self.env()?, game_id, platform, kind, 200)
    }

    /// Where the settings of an instance live, once its game is installed.
    pub fn instance_location(
        &self,
        game_id: &str,
        platform: &str,
    ) -> Result<Option<Location>, String> {
        library::instance_location(&self.env()?, game_id, platform)
    }
}
