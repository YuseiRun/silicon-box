//! Draining installer output and finishing a job.

use super::paths::*;
use super::*;

impl App {
    /// Drain installer messages; switch to the Done screen when it exits.
    pub fn poll_install(&mut self) {
        let mut done = false;
        let mut finished_job = None;
        let mut success = false;
        if let Some(state) = self.install.as_mut() {
            while let Ok(msg) = state.rx.try_recv() {
                match msg {
                    InstallMsg::Line(line) => {
                        if let Some(stage) = stage_for_line(state.job, &line) {
                            if stage > state.current {
                                state.current = stage;
                            }
                        }
                        let line = sanitize(&line);
                        if !line.is_empty() {
                            // kept whole: the log is written to a file when
                            // a job fails (lines are already clamped)
                            state.log.push(line);
                        }
                    }
                    InstallMsg::Done(result) => {
                        success = result.is_ok();
                        if success {
                            state.current = state.job.stages().len() - 1;
                        }
                        finished_job = Some(state.job);
                        state.result = Some(result);
                        done = true;
                    }
                }
            }
        }
        if done {
            self.quit_confirm = false;
            let extract_failed = finished_job == Some(Job::Extract) && !success;
            if finished_job == Some(Job::Extract) {
                if let Some(registry) = &self.registry {
                    let vm_path = self
                        .found_vm
                        .as_ref()
                        .map(|(path, _)| path.clone())
                        .unwrap_or_default();
                    let _ = registry.add_extraction(
                        &vm_path,
                        &self.extract_path,
                        &self.extract_dest,
                        success,
                    );
                }
            }
            if extract_failed {
                // keep the whole failure next to the VM for later reading
                let folder = self
                    .found_vm
                    .as_ref()
                    .and_then(|(path, _)| path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| self.work_dir());
                let base = format!("{}-extract", self.vm_file_stem());
                self.save_log(&folder, &base);
                // stay in the app so the path can be changed and retried
                self.extract_tail = self
                    .install
                    .as_ref()
                    .map(|state| state.log.iter().rev().take(10).rev().cloned().collect())
                    .unwrap_or_default();
                self.reload_extractions();
                self.extract_index = 0;
                self.extract_input_focus = true;
                self.error = Some(match self.extract_failure_reason() {
                    Some(reason) => {
                        format!("Could not extract at {}: {reason}.", self.extract_path)
                    }
                    None => format!(
                        "Could not extract at {}. Ask AI to extract it - this application cannot do it at this point.",
                        self.extract_path
                    ),
                });
                self.step = Step::ExtractPath;
                return;
            }
            if finished_job == Some(Job::Install) && !success {
                self.cleanup_failed_install();
            }
            self.step = Step::Done;
            if success {
                match finished_job {
                    Some(Job::Expand) => self.found_vm = disk::find_vm(&self.work_dir()),
                    Some(Job::Install) => {
                        if let Some(registry) = &self.registry {
                            let name = if self.nickname_input.trim().is_empty() {
                                self.script_name.trim_end_matches(".sh").to_string()
                            } else {
                                self.nickname_input.trim().to_string()
                            };
                            let path = self.wizard_disk_path();
                            let path = path.canonicalize().unwrap_or(path);
                            let _ = registry.add_vm(&name, &path);
                        }
                        self.refresh_vms();
                    }
                    _ => {}
                }

                // the ISO was swapped: remember the old one until the user
                // answers the remove prompt after the next appliance boot
                if finished_job != Some(Job::UpdateIso) {
                    if let Some(old) = self.registry.as_ref().and_then(|r| r.iso_old()) {
                        self.iso_removal_prompt = Some(old);
                    }
                }
            }
            if finished_job == Some(Job::UpdateIso) {
                let old = self.pending_iso_old.take();
                if let (Some(old), Some(registry)) = (old, &self.registry) {
                    if old.is_file() {
                        let _ = registry.set_iso_old(Some(&old));
                    }
                }
                self.iso_local_date = self
                    .local_iso()
                    .and_then(|path| generate::iso_build_date(&path));
            }
            if success && finished_job == Some(Job::Install) {
                let count = self.selected_usb_count();
                if count > 0 {
                    let out = self.wizard_vm_dir();
                    let nickname = self.vm_file_stem();
                    self.ask_usb_rule(&out, &nickname, count);
                }
            }
        }
    }

    /// Keys on the progress screen: k (or Esc) stops an extract/inject job.
    pub(super) fn key_installing(&mut self, key: KeyEvent) {
        let code = key.code;
        if !matches!(code, KeyCode::Char('k') | KeyCode::Esc) {
            return;
        }
        if let Some(state) = &self.install {
            if matches!(state.job, Job::Extract | Job::Inject) {
                state.kill();
                self.notice = Some("Stopping the job...".into());
            }
        }
    }

    /// Ctrl+C: leave at once, or ask first while a job is running; the
    /// second press kills the job and then the app.
    pub(super) fn handle_quit(&mut self) {
        let running = self.install.is_some() && self.step == Step::Installing;
        if !running {
            self.quit = true;
        } else if !self.quit_confirm {
            self.quit_confirm = true;
        } else {
            if let Some(state) = &self.install {
                state.kill();
            }
            self.quit = true;
        }
    }

    /// What the guest said about a failed extraction, when it said
    /// something specific (`### EXTRACT_MISSING`, `### EXTRACT_NO_SPACE`).
    fn extract_failure_reason(&self) -> Option<String> {
        let log = &self.install.as_ref()?.log;
        for line in log.iter().rev() {
            if let Some(path) = line.strip_prefix("### EXTRACT_MISSING ") {
                // the guest sees the VM disk mounted under /mnt
                let path = path.strip_prefix("/mnt").unwrap_or(path);
                return Some(format!("not found inside the VM: {path}"));
            }
            if let Some(rest) = line.strip_prefix("### EXTRACT_NO_SPACE ") {
                let mut need = None;
                let mut available = None;
                for part in rest.split_whitespace() {
                    match part.split_once('=') {
                        Some(("need", value)) => need = Some(human_gib(value)),
                        Some(("available", value)) => available = Some(human_gib(value)),
                        _ => {}
                    }
                }
                return Some(format!(
                    "it needs {} but only {} are free",
                    need.unwrap_or_else(|| "?".into()),
                    available.unwrap_or_else(|| "?".into())
                ));
            }
        }
        None
    }

    /// The finished job's whole log, ending with the error when it failed.
    fn job_log(state: &InstallState) -> String {
        let mut text = state.log.join("\n");
        if let Some(Err(err)) = &state.result {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&format!("error: {err}"));
        }
        text
    }

    /// Write the finished job's log into `folder` as `base.log`
    /// (`base-1.log`, ... when the name is taken) and remember the path.
    fn save_log(&mut self, folder: &Path, base: &str) -> Option<PathBuf> {
        let log = self.install.as_ref().map(Self::job_log).unwrap_or_default();
        let path = unique_log_path(folder, base);
        if std::fs::write(&path, format!("{log}\n")).is_ok() {
            self.install_log_saved = Some(path.clone());
            Some(path)
        } else {
            None
        }
    }

    /// After a failed VM creation: drop the half-written disk (unless an
    /// older image was already there) and keep the whole installer log next
    /// to the VM as NICKNAME.log (NICKNAME-1.log, ... when the name is taken).
    pub(super) fn cleanup_failed_install(&mut self) {
        self.install_disk_removed = false;
        if !self.install_disk_existed {
            self.install_disk_removed = std::fs::remove_file(self.wizard_disk_path()).is_ok();
        }
        let folder = self.wizard_vm_dir();
        let stem = self.vm_file_stem();
        self.save_log(&folder, &stem);
        self.confirm_delete_scripts = self
            .generated
            .as_ref()
            .is_some_and(|files| !files.is_empty());
    }

    /// Called by the main loop after the VM process exits.
    pub fn set_run_finished(&mut self, status: std::io::Result<std::process::ExitStatus>) {
        match status {
            Ok(status) if status.success() => self.error = None,
            Ok(status) => self.error = Some(format!("VM exited with {status}")),
            Err(err) => self.error = Some(format!("failed to run the VM: {err}")),
        }
        self.refresh_vms();
    }
}

/// Bytes as "1.5 GiB" (the raw text when it does not parse).
fn human_gib(bytes: &str) -> String {
    match bytes.parse::<u64>() {
        Ok(bytes) => format!("{:.1} GiB", bytes as f64 / (1u64 << 30) as f64),
        Err(_) => bytes.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    /// Attach a fake install to the app; the sender feeds it messages.
    fn start_fake(app: &mut App, job: Job) -> mpsc::Sender<InstallMsg> {
        let (tx, rx) = mpsc::channel();
        app.install = Some(InstallState {
            job,
            current: 0,
            log: Vec::new(),
            rx,
            result: None,
            pid: Default::default(),
        });
        tx
    }

    #[test]
    fn log_tracks_stages_and_keeps_every_line() {
        let mut temp = bare_app("install-log");
        let app = &mut temp.app;
        let tx = start_fake(app, Job::EditNet);

        tx.send(InstallMsg::Line(">> booting the appliance".into()))
            .unwrap();
        tx.send(InstallMsg::Line("".into())).unwrap();
        tx.send(InstallMsg::Line("\x1b[32mok\x1b[0m".into()))
            .unwrap();
        app.poll_install();
        assert_eq!(app.install.as_ref().unwrap().current, 1);
        assert_eq!(
            app.install.as_ref().unwrap().log,
            [">> booting the appliance", "ok"]
        );

        // nothing is dropped from the log any more
        for n in 0..2100 {
            tx.send(InstallMsg::Line(format!("line {n}"))).unwrap();
        }
        app.poll_install();
        let log = &app.install.as_ref().unwrap().log;
        assert_eq!(log.len(), 2102);
        assert_eq!(log[2], "line 0");
        assert_eq!(log.last().unwrap(), "line 2099");
    }

    #[test]
    fn success_finishes_the_screen() {
        let mut temp = bare_app("install-ok");
        let app = &mut temp.app;
        write_qcow2(&app.work_dir().join("vm.qcow2"), 8);
        let tx = start_fake(app, Job::Expand);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.step, Step::Done);
        assert_eq!(
            app.install.as_ref().unwrap().current,
            EXPAND_STAGES.len() - 1
        );
        // the disk is looked up again after an expand
        assert_eq!(app.found_vm.as_ref().unwrap().1, 8 << 30);
    }

    #[test]
    fn install_success_registers_the_new_vm() {
        let mut temp = temp_app("install-register");
        let app = &mut temp.app;
        app.nickname_input = "demo".into();
        app.list_index = 5;
        let tx = start_fake(app, Job::Install);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.step, Step::Done);
        assert_eq!(app.list_index, 1, "list cursor is clamped after a refresh");
        let vms = app.registry.as_ref().unwrap().vms().unwrap();
        assert_eq!(vms.len(), 1);
        assert_eq!(vms[0].name, "demo");
    }

    #[test]
    fn install_success_without_nickname_uses_the_script_name() {
        let mut temp = temp_app("install-script-name");
        let app = &mut temp.app;
        app.script_name = "run-10GB-I.sh".into();
        let tx = start_fake(app, Job::Install);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        let vms = app.registry.as_ref().unwrap().vms().unwrap();
        assert_eq!(vms[0].name, "run-10GB-I");
    }

    #[test]
    fn success_offers_to_remove_the_old_iso() {
        let mut temp = temp_app("install-iso-prompt");
        let app = &mut temp.app;
        let old = temp.dir.join("archlinux-x86_64.iso.old-2026.12.01");
        std::fs::write(&old, "iso").unwrap();
        app.registry
            .as_ref()
            .unwrap()
            .set_iso_old(Some(&old))
            .unwrap();
        let tx = start_fake(app, Job::EditNet);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.iso_removal_prompt, Some(old));
    }

    #[test]
    fn iso_update_swaps_the_old_iso_record() {
        let mut temp = temp_app("install-iso-update");
        let app = &mut temp.app;
        let old = temp.dir.join("archlinux-x86_64.iso.old-2026.12.01");
        std::fs::write(&old, "iso").unwrap();
        app.pending_iso_old = Some(old.clone());
        // an old ISO recorded earlier is not offered for removal
        app.registry
            .as_ref()
            .unwrap()
            .set_iso_old(Some(&old))
            .unwrap();
        let tx = start_fake(app, Job::UpdateIso);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.step, Step::Done);
        assert!(app.iso_removal_prompt.is_none());
        assert_eq!(app.registry.as_ref().unwrap().iso_old(), Some(old));
        assert!(app.pending_iso_old.is_none());

        // a missing old file is not recorded
        app.registry.as_ref().unwrap().set_iso_old(None).unwrap();
        app.pending_iso_old = Some(temp.dir.join("gone.iso"));
        let tx = start_fake(app, Job::UpdateIso);
        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.registry.as_ref().unwrap().iso_old(), None);
    }

    #[test]
    fn extract_success_is_recorded() {
        let mut temp = temp_app("install-extract-ok");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        write_qcow2(&disk, 4);
        app.found_vm = Some((disk.clone(), 4 << 30));
        app.extract_path = "/etc".into();
        app.extract_dest = "out".into();
        let tx = start_fake(app, Job::Extract);

        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert_eq!(app.step, Step::Done);
        let entries = app.registry.as_ref().unwrap().extractions(&disk).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].success);
        assert_eq!(entries[0].path, "/etc");
    }

    #[test]
    fn extract_failure_stays_on_the_path_screen() {
        let mut temp = temp_app("install-extract-fail");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        write_qcow2(&disk, 4);
        app.found_vm = Some((disk.clone(), 4 << 30));
        app.extract_path = "/root/secret".into();
        app.extract_dest = "out".into();
        app.step = Step::Installing;
        let tx = start_fake(app, Job::Extract);

        for n in 0..12 {
            tx.send(InstallMsg::Line(format!("error {n}"))).unwrap();
        }
        tx.send(InstallMsg::Done(Err("boom".into()))).unwrap();
        app.poll_install();
        assert_eq!(app.step, Step::ExtractPath);
        assert!(app.error.as_ref().unwrap().contains("/root/secret"));
        // the last ten log lines are shown for the retry screen
        assert_eq!(
            app.extract_tail,
            [
                "error 2", "error 3", "error 4", "error 5", "error 6", "error 7", "error 8",
                "error 9", "error 10", "error 11"
            ]
        );
        // the whole log is saved next to the VM
        let saved = app.install_log_saved.clone().unwrap();
        assert_eq!(saved, temp.dir.join("vm-extract.log"));
        let log = std::fs::read_to_string(&saved).unwrap();
        for n in 0..12 {
            assert!(log.contains(&format!("error {n}\n")), "line {n} missing");
        }
        assert!(log.contains("error: boom"));
        assert!(app.extract_input_focus);
        assert_eq!(app.extract_index, 0);
        let entries = app.registry.as_ref().unwrap().extractions(&disk).unwrap();
        assert!(!entries[0].success);

        // a second failure keeps the first log and writes a numbered one
        let tx = start_fake(app, Job::Extract);
        tx.send(InstallMsg::Line("second".into())).unwrap();
        tx.send(InstallMsg::Done(Err("again".into()))).unwrap();
        app.poll_install();
        let saved = app.install_log_saved.clone().unwrap();
        assert_eq!(saved, temp.dir.join("vm-extract-1.log"));
        assert!(std::fs::read_to_string(&saved).unwrap().contains("second"));
    }

    #[test]
    fn extract_failure_explains_the_reason() {
        let mut temp = temp_app("install-extract-reason");
        let app = &mut temp.app;
        app.extract_path = "/home/sibox/file.txt".into();
        app.step = Step::Installing;

        let tx = start_fake(app, Job::Extract);
        tx.send(InstallMsg::Line(
            "### EXTRACT_MISSING /mnt/home/sibox/file.txt".into(),
        ))
        .unwrap();
        tx.send(InstallMsg::Done(Err("boom".into()))).unwrap();
        app.poll_install();
        assert_eq!(
            app.error.as_deref(),
            Some(
                "Could not extract at /home/sibox/file.txt: not found inside the VM: /home/sibox/file.txt."
            )
        );

        let tx = start_fake(app, Job::Extract);
        tx.send(InstallMsg::Line(
            "### EXTRACT_NO_SPACE need=2147483648 available=1073741824".into(),
        ))
        .unwrap();
        tx.send(InstallMsg::Done(Err("boom".into()))).unwrap();
        app.poll_install();
        assert_eq!(
            app.error.as_deref(),
            Some(
                "Could not extract at /home/sibox/file.txt: it needs 2.0 GiB but only 1.0 GiB are free."
            )
        );

        // nothing specific in the log: the generic message stays
        let tx = start_fake(app, Job::Extract);
        tx.send(InstallMsg::Done(Err("boom".into()))).unwrap();
        app.poll_install();
        assert!(app.error.as_deref().unwrap().contains("Ask AI"));
    }

    #[test]
    fn run_finished_reports_the_exit() {
        let mut temp = bare_app("run-finished");
        let app = &mut temp.app;

        let ok = std::process::Command::new("true").status().unwrap();
        app.error = Some("old".into());
        app.set_run_finished(Ok(ok));
        assert!(app.error.is_none());

        let bad = std::process::Command::new("false").status().unwrap();
        app.set_run_finished(Ok(bad));
        assert!(app.error.as_ref().unwrap().contains("VM exited"));

        app.set_run_finished(Err(std::io::Error::other("nope")));
        assert!(app.error.as_ref().unwrap().contains("failed to run the VM"));
    }

    #[test]
    fn ctrl_c_quits_or_confirms_while_a_job_runs() {
        let mut temp = bare_app("install-ctrl-c");
        let app = &mut temp.app;
        // no job: leaves at once
        ctrl(app, 'c');
        assert!(app.quit);

        app.quit = false;
        let _tx = start_fake(app, Job::Extract);
        app.step = Step::Installing;
        ctrl(app, 'c');
        assert!(app.quit_confirm);
        assert!(!app.quit);
        // another key cancels the pending quit
        press(app, KeyCode::Char('x'));
        assert!(!app.quit_confirm);
        ctrl(app, 'c');
        assert!(app.quit_confirm);
        assert!(!app.quit);
        ctrl(app, 'c');
        assert!(app.quit);

        // a job that finishes on its own clears the flag
        app.quit = false;
        let tx = start_fake(app, Job::Inject);
        app.step = Step::Installing;
        ctrl(app, 'c');
        assert!(app.quit_confirm);
        tx.send(InstallMsg::Done(Ok(()))).unwrap();
        app.poll_install();
        assert!(!app.quit_confirm);
    }

    #[test]
    fn kill_stops_a_running_job() {
        let mut temp = bare_app("install-kill");
        let app = &mut temp.app;
        // a script that would run for a long time
        std::fs::write(
            app.work_dir().join("extract-vm.sh"),
            "#!/bin/bash\necho started\nsleep 30\necho never\n",
        )
        .unwrap();
        app.install = Some(InstallState::start(&app.work_dir(), Job::Extract));
        app.step = Step::Installing;

        // wait until the child is registered
        let pid = app.install.as_ref().unwrap().pid.clone();
        for _ in 0..250 {
            if pid.lock().unwrap().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(pid.lock().unwrap().is_some());

        ctrl(app, 'c'); // first: ask
        assert!(!app.quit);
        ctrl(app, 'c'); // second: kill + quit
        assert!(app.quit);

        // the job reports back quickly instead of sleeping 30 s
        let start = std::time::Instant::now();
        let mut done = false;
        while start.elapsed() < std::time::Duration::from_secs(10) {
            app.poll_install();
            if app
                .install
                .as_ref()
                .and_then(|state| state.result.as_ref())
                .is_some()
            {
                done = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(done, "the killed job reported back");
        assert!(
            app.install
                .as_ref()
                .unwrap()
                .result
                .as_ref()
                .unwrap()
                .is_err()
        );
        assert!(!app.install.as_ref().unwrap().log.is_empty());
    }
}
