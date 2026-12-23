//! Arch ISO updates, removal and the Updates screen checks.

use super::*;

/// Packages with pending updates: pacman -Qu, or checkupdates when the
/// sync database is stale or read-only.
pub(super) fn check_pacman_updates() -> Result<Vec<String>, String> {
    let mut errors: Vec<String> = Vec::new();
    for (program, args) in [("pacman", &["-Qu"][..]), ("checkupdates", &[][..])] {
        match Command::new(program).args(args).output() {
            Ok(out) => {
                let names = parse_update_names(&String::from_utf8_lossy(&out.stdout));
                // checkupdates exits 2 when there is nothing to update
                if out.status.success()
                    || !names.is_empty()
                    || (program == "checkupdates" && out.status.code() == Some(2))
                {
                    return Ok(names);
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if !err.is_empty() {
                    errors.push(format!("{program}: {err}"));
                }
            }
            Err(_) => {}
        }
    }
    if errors.is_empty() {
        Err("No pacman on this computer - updates cannot be checked.".into())
    } else {
        Err(errors.join(" | "))
    }
}

/// Newest Arch ISO published on the mirror.
pub(super) fn fetch_latest_iso_date() -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "20", generate::MIRROR_ISO_LISTING])
        .output()
        .map_err(|err| format!("curl is not available: {err}"))?;
    if !out.status.success() {
        return Err(format!("could not reach the mirror ({})", out.status));
    }
    generate::latest_iso_date(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| "no Arch ISO found in the mirror listing".to_string())
}

impl App {
    /// The ISO the appliance scripts would use (ISO folder first).
    pub(super) fn local_iso(&self) -> Option<PathBuf> {
        [
            self.iso_dir.join(generate::ISO_NAME),
            self.work_dir().join(generate::ISO_NAME),
        ]
        .into_iter()
        .find(|path| path.is_file())
    }

    /// Move the ISO when its folder setting is saved.
    pub(super) fn move_iso_between(&mut self, from: &Path, to: &Path) {
        if from == to {
            return;
        }
        match generate::move_iso(from, to) {
            Ok(Some(path)) => {
                self.notice = Some(format!("Moved the Arch ISO to {}.", path.display()));
                self.error = None;
            }
            Ok(None) => {}
            Err(err) => {
                self.error = Some(format!("Could not move the Arch ISO: {err}"));
                self.notice = None;
            }
        }
    }

    /// Run the package and ISO checks shown on the Updates screen.
    pub(super) fn refresh_updates(&mut self) {
        match check_pacman_updates() {
            Ok(names) => {
                self.pacman_updates = names;
                self.pacman_updates_error = None;
            }
            Err(err) => {
                self.pacman_updates.clear();
                self.pacman_updates_error = Some(err);
            }
        }

        self.iso_local_date = self
            .local_iso()
            .and_then(|path| generate::iso_build_date(&path));
        match fetch_latest_iso_date() {
            Ok(date) => {
                self.iso_latest_date = Some(date);
                self.iso_check_error = None;
            }
            Err(err) => {
                self.iso_latest_date = None;
                self.iso_check_error = Some(err);
            }
        }
    }

    pub fn can_download_iso(&self) -> bool {
        match &self.iso_latest_date {
            Some(latest) => match &self.iso_local_date {
                Some(local) => latest > local,
                None => true,
            },
            None => false,
        }
    }

    /// y on the removal prompt: delete the old ISO.
    pub(super) fn remove_old_iso(&mut self, old: &Path) {
        let result = if old.exists() {
            fs::remove_file(old)
        } else {
            Ok(())
        };
        match result {
            Ok(()) => {
                if let Some(registry) = &self.registry {
                    let _ = registry.set_iso_old(None);
                }
                self.iso_removal_prompt = None;
                self.notice = Some(format!("Removed the old ISO {}.", old.display()));
                self.error = None;
            }
            Err(err) => {
                self.error = Some(format!("Could not remove {}: {err}", old.display()));
            }
        }
    }

    /// n on the removal prompt: keep the file, but never use it again.
    pub(super) fn keep_old_iso(&mut self, old: &Path) {
        if let Some(registry) = &self.registry {
            let _ = registry.set_iso_old(None);
        }
        self.iso_removal_prompt = None;
        self.notice = Some(format!(
            "Kept {}. It will not be used again - delete it manually when you no longer need it.",
            old.display()
        ));
        self.error = None;
    }

    /// Start the swap job: download as .new, then rename the old ISO.
    pub(super) fn start_iso_update(&mut self) {
        if !self.can_download_iso() {
            self.notice = Some(if self.iso_latest_date.is_none() {
                "Could not determine the newest Arch ISO - press r to check again.".into()
            } else {
                "The Arch ISO is already up to date.".into()
            });
            return;
        }
        let target = self.iso_dir.join(generate::ISO_NAME);
        if let Some(found) = self.local_iso() {
            if found != target {
                let from = found.parent().map(Path::to_path_buf).unwrap_or_else(cwd);
                if let Err(err) = generate::move_iso(&from, &self.iso_dir) {
                    self.error = Some(format!("Could not move the Arch ISO: {err}"));
                    return;
                }
            }
        }
        let old = generate::old_iso_path(&self.iso_dir, &generate::today_stamp());
        match generate::generate_update_iso(&self.iso_dir, &old) {
            Ok(_) => {
                self.pending_iso_old = Some(old);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&self.iso_dir, Job::UpdateIso));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write the update script: {err}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn iso_app(name: &str) -> TempApp {
        let mut temp = temp_app(name);
        temp.app.iso_latest_date = Some("2026.12.02".into());
        temp.app.iso_local_date = Some("2026.12.01".into());
        temp
    }

    #[test]
    fn local_iso_prefers_the_iso_folder() {
        let mut temp = iso_app("iso-local");
        let app = &mut temp.app;
        assert_eq!(app.local_iso(), None);

        let in_work = app.work_dir().join(generate::ISO_NAME);
        std::fs::write(&in_work, "iso").unwrap();
        assert_eq!(app.local_iso(), Some(in_work.clone()));

        let in_iso_dir = app.iso_dir.join(generate::ISO_NAME);
        std::fs::write(&in_iso_dir, "iso").unwrap();
        assert_eq!(app.local_iso(), Some(in_iso_dir));
    }

    #[test]
    fn moving_the_iso_reports_what_happened() {
        let mut temp = iso_app("iso-move");
        let app = &mut temp.app;
        let from = temp.dir.join("from");
        let to = temp.dir.join("to");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join(generate::ISO_NAME), "iso").unwrap();

        // same folder: nothing happens
        app.move_iso_between(&from, &from);
        assert!(app.notice.is_none());

        // nothing to move
        app.move_iso_between(&to, &from);
        assert!(app.notice.is_none());

        // the ISO moves and the user is told
        app.move_iso_between(&from, &to);
        assert!(to.join(generate::ISO_NAME).is_file());
        assert!(app.notice.as_ref().unwrap().contains("Moved the Arch ISO"));

        // a file where the folder should be is an error
        let blocker = temp.dir.join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        app.move_iso_between(&to, &blocker);
        assert!(app.error.as_ref().unwrap().contains("Could not move"));
        assert!(app.notice.is_none());
    }

    #[test]
    fn download_checks_compare_dates() {
        let mut temp = iso_app("iso-dates");
        let app = &mut temp.app;
        assert!(app.can_download_iso());
        app.iso_local_date = Some("2026.12.02".into());
        assert!(!app.can_download_iso());
        app.iso_local_date = None;
        assert!(app.can_download_iso());
        app.iso_latest_date = None;
        assert!(!app.can_download_iso());
    }

    #[test]
    fn old_iso_answers() {
        let mut temp = iso_app("iso-old");
        let app = &mut temp.app;
        let old = temp.dir.join("old.iso");
        std::fs::write(&old, "iso").unwrap();
        app.registry
            .as_ref()
            .unwrap()
            .set_iso_old(Some(&old))
            .unwrap();
        app.iso_removal_prompt = Some(old.clone());

        app.keep_old_iso(&old);
        assert!(app.iso_removal_prompt.is_none());
        assert!(old.exists());
        assert!(app.registry.as_ref().unwrap().iso_old().is_none());
        assert!(app.notice.as_ref().unwrap().contains("Kept"));

        app.remove_old_iso(&old);
        assert!(!old.exists());
        assert!(app.notice.as_ref().unwrap().contains("Removed"));

        // a missing file is fine too
        app.remove_old_iso(&old);
        assert!(app.notice.as_ref().unwrap().contains("Removed"));

        // a folder cannot be removed as a file
        let dir = temp.dir.join("dir.iso");
        std::fs::create_dir_all(&dir).unwrap();
        app.remove_old_iso(&dir);
        assert!(app.error.as_ref().unwrap().contains("Could not remove"));
    }

    #[test]
    fn update_explains_when_it_cannot_start() {
        let mut temp = iso_app("iso-update-no");
        let app = &mut temp.app;

        app.iso_latest_date = None;
        app.start_iso_update();
        assert!(app.notice.as_ref().unwrap().contains("press r"));

        app.iso_latest_date = Some("2026.12.01".into());
        app.iso_local_date = Some("2026.12.01".into());
        app.start_iso_update();
        assert!(app.notice.as_ref().unwrap().contains("up to date"));
        assert!(app.install.is_none());
    }

    #[test]
    fn update_reports_move_and_write_failures() {
        // a file where the ISO folder should be blocks the move
        let mut temp = iso_app("iso-update-move");
        let app = &mut temp.app;
        let blocker = temp.dir.join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        app.iso_dir = blocker.clone();
        std::fs::write(app.work_dir().join(generate::ISO_NAME), "iso").unwrap();
        app.start_iso_update();
        assert!(app.error.as_ref().unwrap().contains("Could not move"));
        assert!(app.install.is_none());

        // and the script write
        let mut temp = iso_app("iso-update-write");
        let app = &mut temp.app;
        let blocker = temp.dir.join("blocker");
        std::fs::write(&blocker, "x").unwrap();
        app.iso_dir = blocker;
        app.start_iso_update();
        assert!(app.error.as_ref().unwrap().contains("failed to write"));
        assert!(app.install.is_none());
    }
}
