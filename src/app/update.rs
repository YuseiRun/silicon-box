//! The in-app self-update flow: prompt, download, verify, install, restart.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use super::*;
use crate::update::{
    self, CURRENT_VERSION, DownloadEvent, StagedUpdate, Target, Update, UpdateCheck, Version,
    install::{Elevation, InstallError, RestartPlan},
};

/// State owned by the TUI. The actual network and install work runs on
/// background threads and reports progress through channels.
pub struct AppUpdate {
    pub state: UpdateState,
    pub target: Target,
    /// Download/check tool; normally `curl`, overridden by tests.
    pub program: String,
    pub progress: u64,
    pub total: u64,
    pub phase: String,
    pub cancel: Option<Arc<AtomicBool>>,
    pub password: TextInput,
}

#[derive(Debug)]
pub enum UpdateState {
    Idle,
    /// A newer release was found but the start screen was not free to show it.
    Available(Update),
    Checking {
        rx: Receiver<Result<UpdateCheck, String>>,
        manual: bool,
    },
    Prompt(Update),
    Downloading {
        rx: Receiver<DownloadEvent>,
        _update: Update,
    },
    Installing {
        rx: Receiver<Result<RestartPlan, InstallError>>,
        staged: StagedUpdate,
        update: Update,
    },
    Admin {
        staged: StagedUpdate,
        update: Update,
        error: Option<String>,
    },
    Restart {
        update: Update,
        plan: RestartPlan,
    },
    Message {
        title: String,
        lines: Vec<String>,
    },
}

impl AppUpdate {
    pub fn new() -> Self {
        Self {
            state: UpdateState::Idle,
            target: Target::current(),
            program: "curl".into(),
            progress: 0,
            total: 0,
            phase: String::new(),
            cancel: None,
            password: TextInput::new(""),
        }
    }

    /// Whether the update owns the keyboard and draws a modal.
    pub fn visible(&self) -> bool {
        match &self.state {
            UpdateState::Idle | UpdateState::Available(_) => false,
            UpdateState::Checking { manual, .. } => *manual,
            _ => true,
        }
    }

    fn message(&mut self, title: &str, lines: Vec<String>) {
        self.state = UpdateState::Message {
            title: title.to_string(),
            lines,
        };
    }

    fn start_check(&mut self, manual: bool) {
        if !matches!(self.state, UpdateState::Idle) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let target = self.target.clone();
        let program = self.program.clone();
        thread::spawn(move || {
            let current = Version::parse(CURRENT_VERSION)
                .or_else(|| Version::parse("0.0.0"))
                .expect("version literals parse");
            let _ = tx.send(update::check_for_update(&program, &current, &target));
        });
        self.state = UpdateState::Checking { rx, manual };
    }

    fn start_download(&mut self, update: Update) {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = cancel.clone();
        let worker_update = update.clone();
        let target = self.target.clone();
        let program = self.program.clone();
        self.progress = 0;
        self.total = update.asset_size;
        self.phase = "Downloading...".into();
        self.cancel = Some(cancel);
        self.password = TextInput::new("");
        thread::spawn(move || {
            let root = std::env::temp_dir();
            update::download_update(&program, &root, &worker_update, &target, worker_cancel, tx);
        });
        self.state = UpdateState::Downloading {
            rx,
            _update: update,
        };
    }

    fn spawn_install(&mut self, staged: StagedUpdate, update: Update, password: Option<String>) {
        let (tx, rx) = mpsc::channel();
        let worker_staged = staged.clone();
        thread::spawn(move || {
            let result = match password.as_deref() {
                Some(password) => update::install::install_update(
                    &worker_staged,
                    Elevation::Password {
                        sudo: "sudo",
                        password,
                    },
                ),
                None => update::install::install_update(&worker_staged, Elevation::None),
            };
            let _ = tx.send(result);
        });
        self.password = TextInput::new("");
        self.state = UpdateState::Installing { rx, staged, update };
    }

    fn cleanup(staged: &StagedUpdate) {
        let _ = std::fs::remove_dir_all(&staged.temp_dir);
    }
}

impl App {
    /// Kick off the automatic check done once at startup. Kept out of the App
    /// constructor so unit tests never touch the network.
    pub fn start_update_check(&mut self) {
        self.app_update.start_check(false);
    }

    /// Manual check from Settings; always shows its result.
    pub fn check_updates_manually(&mut self) {
        if self.app_update.visible() {
            return;
        }
        self.app_update.state = UpdateState::Idle;
        self.app_update.start_check(true);
    }

    fn finish_update_check(&mut self, result: Result<UpdateCheck, String>, manual: bool) {
        match result {
            Ok(UpdateCheck::Install(update)) => {
                if manual {
                    self.app_update.state = UpdateState::Prompt(update);
                } else {
                    self.app_update.state = UpdateState::Available(update);
                }
            }
            Ok(UpdateCheck::UpToDate { latest }) => {
                if manual {
                    let latest = latest
                        .map(|version| format!(" Latest release: v{version}."))
                        .unwrap_or_default();
                    self.app_update.state = UpdateState::Message {
                        title: "No update".into(),
                        lines: vec![format!(
                            "You already have the newest version (v{CURRENT_VERSION}).{latest}"
                        )],
                    };
                } else {
                    self.app_update.state = UpdateState::Idle;
                }
            }
            Ok(UpdateCheck::Manual {
                version,
                url,
                reason,
            }) => {
                if manual {
                    self.app_update.state = UpdateState::Message {
                        title: "Update available".into(),
                        lines: vec![
                            format!(
                                "v{version} is out, but it cannot be installed automatically: {reason}."
                            ),
                            format!("Download it from {url}"),
                        ],
                    };
                } else {
                    self.app_update.state = UpdateState::Idle;
                }
            }
            Err(err) => {
                if manual {
                    self.app_update.state = UpdateState::Message {
                        title: "Update check failed".into(),
                        lines: vec![err],
                    };
                } else {
                    self.app_update.state = UpdateState::Idle;
                }
            }
        }
    }

    /// Drain update worker messages and surface a startup prompt when the
    /// start screen is free. Called from the main loop.
    pub fn poll_update(&mut self) {
        let state = std::mem::replace(&mut self.app_update.state, UpdateState::Idle);
        match state {
            UpdateState::Checking { rx, manual } => match rx.try_recv() {
                Ok(result) => self.finish_update_check(result, manual),
                Err(mpsc::TryRecvError::Empty) => {
                    self.app_update.state = UpdateState::Checking { rx, manual };
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.finish_update_check(
                        Err("the update check stopped unexpectedly".into()),
                        manual,
                    );
                }
            },
            UpdateState::Downloading { rx, _update } => {
                let mut keep = true;
                let mut install = None;
                let mut failure = None;
                let mut cancelled = false;
                loop {
                    match rx.try_recv() {
                        Ok(DownloadEvent::Progress { downloaded, total }) => {
                            self.app_update.progress = downloaded;
                            if total > 0 {
                                self.app_update.total = total;
                            }
                        }
                        Ok(DownloadEvent::Verifying) => {
                            self.app_update.phase = "Verifying checksum...".into();
                        }
                        Ok(DownloadEvent::Done(result)) => match *result {
                            Ok(staged) => {
                                install = Some(staged);
                                keep = false;
                                break;
                            }
                            Err(err) => {
                                cancelled = err.to_ascii_lowercase().contains("cancel");
                                failure = Some(err);
                                keep = false;
                                break;
                            }
                        },
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            keep = false;
                            failure = Some("the download stopped unexpectedly".into());
                            break;
                        }
                    }
                }
                if let Some(staged) = install {
                    self.app_update.cancel = None;
                    let update = staged.update.clone();
                    self.app_update.spawn_install(staged, update, None);
                } else if let Some(err) = failure {
                    self.app_update.cancel = None;
                    if cancelled {
                        self.app_update.state = UpdateState::Idle;
                    } else {
                        self.app_update.message("Update failed", vec![err]);
                    }
                } else if keep {
                    self.app_update.state = UpdateState::Downloading { rx, _update };
                }
            }
            UpdateState::Installing { rx, staged, update } => match rx.try_recv() {
                Ok(Ok(plan)) => {
                    self.app_update.state = UpdateState::Restart { update, plan };
                }
                Ok(Err(InstallError::NeedsAdmin(err))) => {
                    self.app_update.password = TextInput::new("");
                    self.app_update.state = UpdateState::Admin {
                        staged,
                        update,
                        error: Some(err),
                    };
                }
                Ok(Err(InstallError::Failed(err))) => {
                    AppUpdate::cleanup(&staged);
                    self.app_update.message("Update failed", vec![err]);
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.app_update.state = UpdateState::Installing { rx, staged, update };
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    AppUpdate::cleanup(&staged);
                    self.app_update.message(
                        "Update failed",
                        vec!["the installer stopped unexpectedly".into()],
                    );
                }
            },
            other => self.app_update.state = other,
        }

        // A startup result waits until the user is back at the start screen
        // and nothing else owns a modal.
        let surface = self.step == Step::Start
            && self.install.is_none()
            && matches!(self.app_update.state, UpdateState::Available(_));
        if surface
            && let UpdateState::Available(update) =
                std::mem::replace(&mut self.app_update.state, UpdateState::Idle)
        {
            self.app_update.state = UpdateState::Prompt(update);
        }
    }

    /// Handle one key while an update modal is visible. Returns true when the
    /// key was consumed.
    pub fn handle_update_key(&mut self, key: KeyEvent) -> bool {
        if !self.app_update.visible() {
            return false;
        }
        let code = key.code;
        let state = std::mem::replace(&mut self.app_update.state, UpdateState::Idle);
        match state {
            UpdateState::Checking { rx, manual } => {
                if !manual || !matches!(code, KeyCode::Esc | KeyCode::Enter) {
                    self.app_update.state = UpdateState::Checking { rx, manual };
                }
            }
            UpdateState::Prompt(update) => match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.app_update.start_download(update),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {}
                _ => self.app_update.state = UpdateState::Prompt(update),
            },
            UpdateState::Downloading { rx, _update } => {
                if code == KeyCode::Esc
                    && let Some(cancel) = &self.app_update.cancel
                {
                    cancel.store(true, Ordering::Relaxed);
                    self.app_update.phase = "Cancelling...".into();
                }
                self.app_update.state = UpdateState::Downloading { rx, _update };
            }
            UpdateState::Installing { rx, staged, update } => {
                self.app_update.state = UpdateState::Installing { rx, staged, update };
            }
            UpdateState::Admin {
                staged,
                update,
                error,
            } => match self.app_update.password.handle(key, false) {
                Outcome::Submit => {
                    if self.app_update.password.value.is_empty() {
                        self.app_update.state = UpdateState::Admin {
                            staged,
                            update,
                            error: Some("Enter your sudo password (Esc to cancel).".into()),
                        };
                    } else {
                        let password = self.app_update.password.value.clone();
                        self.app_update
                            .spawn_install(staged, update, Some(password));
                    }
                }
                Outcome::Cancel => {
                    AppUpdate::cleanup(&staged);
                }
                Outcome::Handled => {
                    self.app_update.state = UpdateState::Admin {
                        staged,
                        update,
                        error,
                    };
                }
            },
            UpdateState::Restart { update, plan } => match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.restart = Some(plan);
                    self.quit = true;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    if plan.staged.is_some() {
                        update::install::discard_restart(&plan);
                    }
                }
                _ => {
                    self.app_update.state = UpdateState::Restart { update, plan };
                }
            },
            UpdateState::Message { title, lines } => {
                if !matches!(
                    code,
                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('n') | KeyCode::Char('N')
                ) {
                    self.app_update.state = UpdateState::Message { title, lines };
                }
            }
            other => self.app_update.state = other,
        }
        true
    }
}

impl Default for AppUpdate {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;
    use crate::update::{Asset, Release};
    use std::time::Duration;

    #[cfg(unix)]
    fn fake_curl(dir: &Path, release_json: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-curl");
        let script = format!(
            "#!/bin/sh\nfor arg in \"$@\"; do last=\"$arg\"; done\ncase \"$last\" in\n*releases/latest*) cat <<'EOF'\n{release_json}\nEOF\n;;\n*sha256*) printf '%s  silicon-box-linux-x86_64\\n' 'ea36e4da4017000028db7794d946b152540d7c68bbdb6c60e999f1dce19a409b' ;;\n*) printf 'PAYLOAD' ;;\nesac\n"
        );
        std::fs::write(&path, script).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path
    }

    fn fixture_json(version: &str, dir: &Path) -> String {
        let target = Target {
            os: Os::Linux,
            arch: "x86_64".into(),
            exe: dir.join("silicon-box"),
            bundle: None,
        };
        let name = update::asset_name(&target).unwrap();
        format!(
            r#"{{"tag_name":"v{version}","html_url":"https://example/release","draft":false,"prerelease":false,"assets":[
              {{"name":"{name}","browser_download_url":"https://example/{name}","size":7}},
              {{"name":"{name}.sha256","browser_download_url":"https://example/{name}.sha256","size":80}}
            ]}}"#
        )
    }

    use crate::update::Os;

    fn fixture_update(dir: &Path) -> (Target, Update) {
        let target = Target {
            os: Os::Linux,
            arch: "x86_64".into(),
            exe: dir.join("silicon-box"),
            bundle: None,
        };
        let json = fixture_json("9.9.9", dir);
        let release = update::parse_release(&json).unwrap();
        let current = Version::parse(CURRENT_VERSION).unwrap();
        match update::check_release(&current, &release, &target) {
            UpdateCheck::Install(update) => (target, update),
            other => panic!("expected install, got {other:?}"),
        }
    }

    fn wait_for(app: &mut App, done: impl Fn(&UpdateState) -> bool) {
        for _ in 0..500 {
            app.poll_update();
            if done(&app.app_update.state) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("update state did not settle");
    }

    fn dummy_update() -> Update {
        Update {
            version: Version::parse("9.9.9").unwrap(),
            tag: "v9.9.9".into(),
            release_url: String::new(),
            asset_name: "asset".into(),
            asset_url: String::new(),
            asset_size: 7,
            checksum_url: String::new(),
        }
    }

    fn dummy_staged(dir: &Path) -> StagedUpdate {
        let work = dir.join("update-work");
        std::fs::create_dir_all(&work).unwrap();
        StagedUpdate {
            update: dummy_update(),
            file: work.join("asset"),
            temp_dir: work,
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: dir.join("silicon-box"),
                bundle: None,
            },
        }
    }

    #[test]
    fn keys_are_ignored_without_a_visible_modal() {
        let mut temp = bare_app("update-hidden");
        let app = &mut temp.app;
        let state = UpdateState::Available(dummy_update());
        app.app_update.state = state;
        assert!(!app.app_update.visible());
        // Available is not a modal, so Esc reaches the start screen and quits.
        press(app, KeyCode::Esc);
        assert!(app.quit);
    }

    #[test]
    fn manual_check_failure_is_reported_and_closes() {
        let mut temp = bare_app("update-fail");
        let app = &mut temp.app;
        app.app_update.program = temp.dir.join("missing-curl").display().to_string();
        app.check_updates_manually();
        assert!(app.app_update.visible());
        wait_for(app, |state| matches!(state, UpdateState::Message { .. }));
        match &app.app_update.state {
            UpdateState::Message { title, lines } => {
                assert!(title.contains("failed"));
                assert!(!lines.is_empty());
            }
            other => panic!("unexpected {other:?}"),
        }
        press(app, KeyCode::Enter);
        assert!(matches!(app.app_update.state, UpdateState::Idle));
    }

    #[cfg(unix)]
    #[test]
    fn startup_check_waits_for_the_start_screen_then_prompts() {
        let mut temp = bare_app("update-startup");
        let (target, _) = fixture_update(&temp.dir);
        let json = fixture_json("9.9.9", &temp.dir);
        let app = &mut temp.app;
        app.app_update.program = fake_curl(&temp.dir, &json).display().to_string();
        app.app_update.target = target;
        app.step = Step::Settings;
        app.start_update_check();
        wait_for(app, |state| matches!(state, UpdateState::Available(_)));
        // still in Settings: no modal yet
        assert!(!app.app_update.visible());
        app.poll_update();
        assert!(matches!(app.app_update.state, UpdateState::Available(_)));

        app.step = Step::Start;
        app.poll_update();
        assert!(matches!(app.app_update.state, UpdateState::Prompt(_)));
        assert!(app.app_update.visible());
        press(app, KeyCode::Char('n'));
        assert!(matches!(app.app_update.state, UpdateState::Idle));
    }

    #[cfg(unix)]
    #[test]
    fn accepting_downloads_verifies_installs_and_offers_restart() {
        let mut temp = bare_app("update-flow");
        let (target, update) = fixture_update(&temp.dir);
        let json = fixture_json("9.9.9", &temp.dir);
        std::fs::write(&target.exe, "old binary").unwrap();
        let app = &mut temp.app;
        app.app_update.program = fake_curl(&temp.dir, &json).display().to_string();
        app.app_update.target = target.clone();
        app.app_update.state = UpdateState::Prompt(update);
        press(app, KeyCode::Char('y'));
        assert!(matches!(
            app.app_update.state,
            UpdateState::Downloading { .. }
        ));
        wait_for(app, |state| {
            matches!(
                state,
                UpdateState::Restart { .. } | UpdateState::Message { .. }
            )
        });
        assert!(
            matches!(app.app_update.state, UpdateState::Restart { .. }),
            "state was not Restart"
        );
        assert_eq!(std::fs::read(&target.exe).unwrap(), b"PAYLOAD");

        // declining the restart keeps the installed version for next launch
        press(app, KeyCode::Char('n'));
        assert!(matches!(app.app_update.state, UpdateState::Idle));
        assert_eq!(std::fs::read(&target.exe).unwrap(), b"PAYLOAD");
    }

    #[cfg(unix)]
    #[test]
    fn manual_check_finds_an_update_and_esc_cancels_a_download() {
        let mut temp = bare_app("update-manual");
        let (target, _) = fixture_update(&temp.dir);
        let json = fixture_json("9.9.9", &temp.dir);
        let app = &mut temp.app;
        app.app_update.program = fake_curl(&temp.dir, &json).display().to_string();
        app.app_update.target = target;
        app.step = Step::Settings;
        app.check_updates_manually();
        wait_for(app, |state| matches!(state, UpdateState::Prompt(_)));
        press(app, KeyCode::Char('n'));
        assert!(matches!(app.app_update.state, UpdateState::Idle));

        // A downloading modal consumes Esc as a cancel, not a quit.
        let (_tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        app.app_update.cancel = Some(cancel.clone());
        app.app_update.phase = "Downloading...".into();
        app.app_update.state = UpdateState::Downloading {
            rx,
            _update: dummy_update(),
        };
        press(app, KeyCode::Esc);
        assert!(cancel.load(Ordering::Relaxed));
        assert!(app.app_update.phase.contains("Cancelling"));
        assert!(matches!(
            app.app_update.state,
            UpdateState::Downloading { .. }
        ));
        assert!(!app.quit);
    }

    #[test]
    fn manual_checking_can_be_dismissed() {
        let mut temp = bare_app("update-checking");
        let app = &mut temp.app;
        let (_tx, rx) = mpsc::channel();
        app.app_update.state = UpdateState::Checking { rx, manual: true };
        assert!(app.app_update.visible());
        press(app, KeyCode::Esc);
        assert!(matches!(app.app_update.state, UpdateState::Idle));
    }

    #[test]
    fn admin_prompt_cleans_up_on_cancel_and_requires_a_password() {
        let mut temp = bare_app("update-admin");
        let app = &mut temp.app;
        let staged = dummy_staged(&temp.dir);
        let work = staged.temp_dir.clone();
        app.app_update.state = UpdateState::Admin {
            staged,
            update: dummy_update(),
            error: Some("need admin".into()),
        };
        assert!(app.app_update.visible());
        press(app, KeyCode::Enter);
        // no password: still there, with an explanation
        match &app.app_update.state {
            UpdateState::Admin { error, .. } => {
                assert!(error.as_ref().unwrap().contains("password"))
            }
            other => panic!("unexpected {other:?}"),
        }
        press(app, KeyCode::Esc);
        assert!(matches!(app.app_update.state, UpdateState::Idle));
        assert!(!work.exists());
    }

    #[test]
    fn restart_prompt_discards_staged_windows_file_or_requests_restart() {
        let mut temp = bare_app("update-restart");
        let app = &mut temp.app;
        let staged_file = temp.dir.join("silicon-box.exe.new");
        std::fs::write(&staged_file, "new").unwrap();
        let plan = RestartPlan {
            executable: temp.dir.join("silicon-box.exe"),
            staged: Some(staged_file.clone()),
            cleanup: vec![],
            parent_pid: 1,
        };
        app.app_update.state = UpdateState::Restart {
            update: dummy_update(),
            plan,
        };
        press(app, KeyCode::Char('n'));
        assert!(!staged_file.exists());
        assert!(matches!(app.app_update.state, UpdateState::Idle));

        let plan = RestartPlan {
            executable: temp.dir.join("silicon-box"),
            staged: None,
            cleanup: vec![],
            parent_pid: 1,
        };
        app.app_update.state = UpdateState::Restart {
            update: dummy_update(),
            plan: plan.clone(),
        };
        press(app, KeyCode::Char('y'));
        assert!(app.quit);
        assert_eq!(app.restart, Some(plan));
    }

    #[test]
    fn installer_failure_reports_and_cleans_up() {
        let mut temp = bare_app("update-install-fail");
        let app = &mut temp.app;
        let staged = dummy_staged(&temp.dir);
        let work = staged.temp_dir.clone();
        // A failed target path makes the direct installer fail.
        app.app_update.target = staged.target.clone();
        app.app_update.spawn_install(staged, dummy_update(), None);
        wait_for(app, |state| matches!(state, UpdateState::Message { .. }));
        assert!(!work.exists());
    }

    #[test]
    fn manual_result_messages_explain_up_to_date_and_manual_downloads() {
        let mut temp = bare_app("update-messages");
        let app = &mut temp.app;
        let latest = Version::parse(CURRENT_VERSION).unwrap();
        app.finish_update_check(
            Ok(UpdateCheck::UpToDate {
                latest: Some(latest),
            }),
            true,
        );
        match &app.app_update.state {
            UpdateState::Message { title, lines } => {
                assert!(title.contains("No update"));
                assert!(lines[0].contains(CURRENT_VERSION));
            }
            other => panic!("unexpected {other:?}"),
        }
        app.finish_update_check(
            Ok(UpdateCheck::Manual {
                version: Version::parse("9.9.9").unwrap(),
                url: "https://example/release".into(),
                reason: "no checksum".into(),
            }),
            true,
        );
        match &app.app_update.state {
            UpdateState::Message { title, lines } => {
                assert!(title.contains("available"));
                assert!(lines[1].contains("https://example/release"));
            }
            other => panic!("unexpected {other:?}"),
        }
        // startup failures and manual-only notices stay quiet
        app.finish_update_check(Err("offline".into()), false);
        assert!(matches!(app.app_update.state, UpdateState::Idle));
        app.finish_update_check(
            Ok(UpdateCheck::Manual {
                version: Version::parse("9.9.9").unwrap(),
                url: String::new(),
                reason: String::new(),
            }),
            false,
        );
        assert!(matches!(app.app_update.state, UpdateState::Idle));
    }

    #[test]
    fn message_modal_only_closes_on_its_keys() {
        let mut temp = bare_app("update-msg-keys");
        let app = &mut temp.app;
        app.app_update.state = UpdateState::Message {
            title: "Update".into(),
            lines: vec!["hello".into()],
        };
        press(app, KeyCode::Char('y'));
        assert!(app.app_update.visible());
        press(app, KeyCode::Enter);
        assert!(matches!(app.app_update.state, UpdateState::Idle));
    }

    #[test]
    fn release_asset_lookup_helpers_stay_constructible() {
        let _ = Asset {
            name: "asset".into(),
            url: "url".into(),
            size: 1,
        };
        let _ = Release {
            version: Version::parse("1.2.3").unwrap(),
            tag: "v1.2.3".into(),
            url: "url".into(),
            assets: vec![],
        };
    }
}
