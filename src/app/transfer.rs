//! Extract and inject flows, and path completion.

use super::paths::*;
use super::*;

/// Collapse duplicate paths: keep every failure and only the newest
/// success per path. Input and output are newest-first.
pub fn dedupe_extractions(entries: Vec<registry::Extraction>) -> Vec<registry::Extraction> {
    let mut successful: Vec<String> = Vec::new();
    entries
        .into_iter()
        .filter(|entry| {
            if entry.success {
                if successful.contains(&entry.path) {
                    return false;
                }
                successful.push(entry.path.clone());
            }
            true
        })
        .collect()
}

impl App {
    pub(super) fn refresh_completions(&mut self) {
        let input = match self.step {
            Step::ImportPath => self.import_input.clone(),
            Step::ExtractDest => self.extract_dest.clone(),
            Step::InjectPaths => self.inject_completion_input(),
            _ => {
                self.completions.clear();
                return;
            }
        };
        let base = self.completion_base();
        self.completions = host_completions(&input, &base);
        self.completion_index = 0;
    }

    /// Folder relative input is completed from: the VM folder for imports,
    /// the home folder for inject paths, the cwd for everything else.
    pub(super) fn completion_base(&self) -> PathBuf {
        match self.step {
            Step::ImportPath => self.vm_dir.clone(),
            Step::InjectPaths => home_dir().unwrap_or_else(|| self.work_dir()),
            _ => self.work_dir(),
        }
    }

    /// What completion applies to in the inject input: the segment after the
    /// last comma, or the current directory while that segment is empty.
    pub(super) fn inject_completion_input(&self) -> String {
        let segment = self
            .inject_input
            .rsplit(',')
            .next()
            .unwrap_or("")
            .trim_start();
        if !segment.is_empty() {
            return segment.to_string();
        }
        // start browsing in the user's home folder
        let mut dir = home_dir()
            .unwrap_or_else(|| self.work_dir())
            .display()
            .to_string();
        if !dir.ends_with('/') {
            dir.push('/');
        }
        dir
    }

    /// What the inject input starts with: the user's home folder. Pasting
    /// files replaces it, so pasted paths never get the home dir added.
    pub(super) fn inject_start_input(&self) -> String {
        home_dir()
            .map(|home| format!("{}/", home.display()))
            .unwrap_or_default()
    }

    /// Folder injected files go to by default: the inbox in the VM user's
    /// home (created when the VM is installed).
    pub(super) fn default_inject_dest(&self) -> String {
        let user = self.username.value.trim();
        if user.is_empty() || user == "root" {
            "/root/inbox".to_string()
        } else {
            format!("/home/{user}/inbox")
        }
    }

    /// Split the inject input into the part before the last comma (comma
    /// included) and the segment being typed.
    pub(super) fn inject_split(&self) -> (String, String) {
        match self.inject_input.rfind(',') {
            Some(index) => (
                self.inject_input[..=index].to_string(),
                self.inject_input[index + 1..].to_string(),
            ),
            None => (String::new(), self.inject_input.clone()),
        }
    }

    pub(super) fn accept_completion(&mut self) {
        let Some(completion) = self.completions.get(self.completion_index).cloned() else {
            return;
        };
        match self.step {
            Step::ImportPath => {
                self.import_input = completion;
                self.refresh_completions();
            }
            Step::ExtractDest => {
                self.extract_dest = completion;
                self.refresh_completions();
            }
            Step::InjectPaths => {
                let (head, _) = self.inject_split();
                let separator = if head.is_empty() { "" } else { " " };
                let next = format!("{head}{separator}{completion}");
                // a finished file is followed by a comma so the next path
                // can be typed straight away; folders keep completing
                if completion.ends_with('/') {
                    self.inject_input = next;
                    self.refresh_completions();
                } else {
                    self.inject_input = format!("{next}, ");
                    self.completions.clear();
                }
            }
            _ => return,
        }
    }

    pub(super) fn reload_extractions(&mut self) {
        let vm_path = self
            .found_vm
            .as_ref()
            .map(|(path, _)| path.clone())
            .unwrap_or_default();
        let mut entries = self
            .registry
            .as_ref()
            .and_then(|registry| registry.extractions(&vm_path).ok())
            .unwrap_or_default();
        entries = dedupe_extractions(entries);
        entries.reverse(); // newest last, closest to the input
        self.extractions = entries;
        if self.extractions.is_empty() {
            self.extract_index = 0;
        } else {
            self.extract_index = self.extract_index.min(self.extractions.len() - 1);
        }
    }

    pub(super) fn extract_dest_path(&self) -> PathBuf {
        let raw = self.extract_dest.trim();
        if raw.is_empty() {
            self.work_dir().join("extracted")
        } else if Path::new(raw).is_absolute() {
            PathBuf::from(raw)
        } else {
            self.work_dir().join(raw)
        }
    }

    /// Enter on the destination screen: warn first if something would be
    /// overwritten, otherwise start.
    pub(super) fn request_extract(&mut self) {
        let base = Path::new(self.extract_path.trim_end_matches('/'))
            .file_name()
            .map(|name| name.to_string_lossy().to_string());
        if let Some(base) = base {
            let target = self.extract_dest_path().join(&base);
            if target.exists() {
                self.extract_overwrite = Some(target.display().to_string());
                return;
            }
        }
        self.start_extract();
    }

    pub(super) fn start_inject(&mut self) {
        let items: Vec<String> = self
            .inject_items
            .iter()
            .filter(|item| item.exists)
            .map(|item| item.path.clone())
            .collect();
        if items.is_empty() {
            self.error = Some("Nothing to inject.".into());
            return;
        }
        let disk = self.vm_disk_name();
        let out = self.work_dir();
        match generate::generate_inject(&disk, &items, &self.inject_dest, &self.iso_dir, &out) {
            Ok(file) => {
                self.generated = Some(vec![file]);
                self.error = None;
                self.install = Some(InstallState::start(&out, Job::Inject));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write script: {err}")),
        }
    }

    pub(super) fn start_extract(&mut self) {
        if let Some((path, _)) = self.found_vm.clone() {
            let locked = Command::new("qemu-img")
                .args(["info", &path.display().to_string()])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|status| !status.success())
                .unwrap_or(false);
            if locked {
                self.error = Some(
                    "The VM image is in use (is the VM running?). Shut it down and retry.".into(),
                );
                return;
            }
        }
        let path = match normalize_vm_path(&self.extract_path) {
            Some(path) => path,
            None => {
                self.error = Some("Enter an absolute path inside the VM (no ..).".into());
                return;
            }
        };
        let dest = self.extract_dest_path();
        let out = self.work_dir();
        self.extract_tail.clear();
        self.install_log_saved = None;
        match generate::generate_extract(
            &self.vm_disk_name(),
            &path,
            &dest,
            &self.extract_command,
            &self.iso_dir,
            &out,
        ) {
            Ok(file) => {
                self.generated = Some(vec![file]);
                self.error = None;
                self.install = Some(InstallState::start(&out, Job::Extract));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write script: {err}")),
        }
    }

    pub(super) fn key_extract_path(&mut self, key: KeyEvent) {
        let code = key.code;
        {
            let has_history = !self.extractions.is_empty();
            match code {
                KeyCode::Up | KeyCode::Char('k') if has_history => {
                    if self.extract_input_focus {
                        self.extract_input_focus = false;
                        self.extract_index = self.extractions.len() - 1;
                    } else {
                        self.extract_index = (self.extract_index + self.extractions.len() - 1)
                            % self.extractions.len();
                    }
                }
                KeyCode::Down | KeyCode::Char('j') if has_history => {
                    if !self.extract_input_focus {
                        if self.extract_index + 1 < self.extractions.len() {
                            self.extract_index += 1;
                        } else {
                            self.extract_input_focus = true;
                        }
                    }
                }
                KeyCode::Tab if has_history => {
                    self.extract_input_focus = !self.extract_input_focus;
                    if !self.extract_input_focus {
                        self.extract_index = self.extractions.len() - 1;
                    }
                }
                KeyCode::Delete | KeyCode::Char('d')
                    if !self.extract_input_focus && has_history =>
                {
                    let entry = self.extractions[self.extract_index].clone();
                    if let Some(registry) = &self.registry {
                        let _ = registry.remove_extraction(entry.id);
                    }
                    self.reload_extractions();
                }
                KeyCode::Char(c) if self.extract_input_focus && !c.is_control() => {
                    self.extract_path.push(c)
                }
                KeyCode::Backspace if self.extract_input_focus => {
                    self.extract_path.pop();
                }
                KeyCode::Enter => {
                    if !self.extract_input_focus && has_history {
                        let entry = self.extractions[self.extract_index].clone();
                        self.extract_path = entry.path;
                        self.extract_dest = entry.dest;
                        self.error = None;
                        self.step = Step::ExtractDest;
                        self.refresh_completions();
                    } else if normalize_vm_path(&self.extract_path).is_some() {
                        self.error = None;
                        self.step = Step::ExtractDest;
                        self.refresh_completions();
                    } else {
                        self.error = Some("Enter an absolute path inside the VM (no ..).".into());
                    }
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::VmMenu,
                _ => {}
            }
        }
    }
    pub(super) fn key_extract_dest(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => {
                self.extract_dest.push(c);
                self.refresh_completions();
            }
            KeyCode::Backspace => {
                self.extract_dest.pop();
                self.refresh_completions();
            }
            KeyCode::Tab | KeyCode::Right => self.accept_completion(),
            KeyCode::Up if !self.completions.is_empty() => {
                self.completion_index =
                    (self.completion_index + self.completions.len() - 1) % self.completions.len();
            }
            KeyCode::Down if !self.completions.is_empty() => {
                self.completion_index = (self.completion_index + 1) % self.completions.len();
            }
            KeyCode::Enter => self.request_extract(),
            KeyCode::Esc | KeyCode::Char('h') => {
                self.extract_overwrite = None;
                self.step = Step::ExtractPath;
            }
            _ => {}
        }
    }
    pub(super) fn key_inject_paths(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => {
                self.inject_input.push(c);
                self.refresh_completions();
            }
            KeyCode::Backspace => {
                self.inject_input.pop();
                self.refresh_completions();
            }
            KeyCode::Tab | KeyCode::Right => self.accept_completion(),
            KeyCode::Up if !self.completions.is_empty() => {
                self.completion_index =
                    (self.completion_index + self.completions.len() - 1) % self.completions.len();
            }
            KeyCode::Down if !self.completions.is_empty() => {
                self.completion_index = (self.completion_index + 1) % self.completions.len();
            }
            KeyCode::Enter => {
                self.completions.clear();
                if self.inject_input == self.inject_checked_for {
                    self.step = Step::InjectDest;
                } else {
                    let items = parse_inject_items(&self.inject_input);
                    if items.is_empty() {
                        self.error = Some("Enter at least one file or folder.".into());
                    } else if items.iter().any(|item| !item.exists) {
                        self.error = Some("Some paths do not exist - fix them first.".into());
                    } else {
                        self.error = None;
                    }
                    self.inject_items = items;
                    self.inject_checked_for = self.inject_input.clone();
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => {
                self.completions.clear();
                self.step = Step::VmMenu;
            }
            _ => {}
        }
    }
    pub(super) fn key_inject_dest(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => self.inject_dest.push(c),
            KeyCode::Backspace => {
                self.inject_dest.pop();
            }
            KeyCode::Enter => self.start_inject(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::InjectPaths,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    /// An app with a fake ISO so a spawned appliance script exits at the
    /// missing-disk check instead of downloading anything.
    fn safe_app(name: &str) -> TempApp {
        let temp = temp_app(name);
        std::fs::write(temp.app.iso_dir.join(generate::ISO_NAME), "iso").unwrap();
        temp
    }

    fn entry(id: i64, path: &str, dest: &str, success: bool) -> registry::Extraction {
        registry::Extraction {
            id,
            path: path.to_string(),
            dest: dest.to_string(),
            success,
        }
    }

    #[test]
    fn dedupe_keeps_failures_and_the_newest_success() {
        let entries = vec![
            entry(4, "/a", "out", true),
            entry(3, "/a", "out", false),
            entry(2, "/a", "out", true),
            entry(1, "/b", "out", true),
        ];
        let deduped = dedupe_extractions(entries);
        assert_eq!(
            deduped.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![4, 3, 1]
        );
    }

    #[test]
    fn completions_follow_the_screen() {
        let mut temp = safe_app("transfer-completions");
        let app = &mut temp.app;
        let dir = temp.dir.clone();
        std::fs::create_dir_all(dir.join("work/usr")).unwrap();
        std::fs::write(dir.join("work/usr-file"), "").unwrap();

        // a screen without paths clears the list
        app.completions = vec!["stale".into()];
        app.step = Step::Start;
        app.refresh_completions();
        assert!(app.completions.is_empty());

        // imports are completed from the VM folder
        app.step = Step::ImportPath;
        app.import_input = format!("{}/us", app.vm_dir.display());
        app.refresh_completions();
        assert!(app.completions.is_empty(), "the VM folder is empty");

        // inject paths are completed from the typed folder
        app.step = Step::InjectPaths;
        app.inject_input = format!("{}/us", app.work_dir().display());
        app.refresh_completions();
        assert!(app.completions.iter().any(|c| c.ends_with("usr/")));
        assert!(app.completions.iter().any(|c| c.ends_with("usr-file")));

        // extract destinations too
        app.step = Step::ExtractDest;
        app.extract_dest = format!("{}/us", app.work_dir().display());
        app.refresh_completions();
        assert!(app.completions.iter().any(|c| c.ends_with("usr/")));
    }

    #[test]
    fn inject_completion_starts_in_the_home_folder() {
        let mut temp = safe_app("transfer-home");
        let app = &mut temp.app;
        app.inject_input.clear();
        let start = app.inject_completion_input();
        let expected = home_dir().unwrap_or_else(|| app.work_dir());
        assert_eq!(start, format!("{}/", expected.display()));

        // once something is typed, that segment is used instead
        app.inject_input = "/tmp/so".into();
        assert_eq!(app.inject_completion_input(), "/tmp/so");
    }

    #[test]
    fn inject_input_starts_in_home_and_paste_replaces_it() {
        let mut temp = safe_app("transfer-start-input");
        let app = &mut temp.app;
        let start = app.inject_start_input();
        match home_dir() {
            Some(home) => assert_eq!(start, format!("{}/", home.display())),
            None => assert!(start.is_empty()),
        }

        // typing continues from the prefix
        app.step = Step::InjectPaths;
        app.inject_input = start.clone();
        press(app, KeyCode::Char('x'));
        assert_eq!(app.inject_input, format!("{start}x"));

        // pasting replaces an untouched prefix: no home dir is added
        app.inject_input = start.clone();
        app.handle_paste("file.txt");
        assert_eq!(app.inject_input, "file.txt, ");

        // a prefix the user edited is kept
        app.inject_input = format!("{start}typed/");
        app.handle_paste("other.txt");
        assert!(app.inject_input.starts_with(&format!("{start}typed/")));

        let Some(home) = home_dir() else { return };
        let start = format!("{}/", home.display());

        // an absolute path under home loses the home prefix
        app.inject_input = start.clone();
        app.handle_paste(&format!("{start}projects/foo.txt"));
        assert_eq!(app.inject_input, "projects/foo.txt, ");

        // folders keep their trailing slash
        app.inject_input = start.clone();
        app.handle_paste(&format!("{start}Downloads/"));
        assert_eq!(app.inject_input, "Downloads/, ");

        // the home folder itself is kept
        app.inject_input = start.clone();
        app.handle_paste(&start);
        assert_eq!(app.inject_input, format!("{start}, "));

        // a lookalike path is not stripped
        let lookalike = format!("{}2/notes.txt", start.trim_end_matches('/'));
        app.inject_input = start.clone();
        app.handle_paste(&lookalike);
        assert_eq!(app.inject_input, format!("{lookalike}, "));

        // a deeper input strips its own folder
        app.inject_input = format!("{start}sub/");
        app.handle_paste(&format!("{start}sub/a.txt"));
        assert_eq!(app.inject_input, format!("{start}sub/a.txt, "));
    }

    #[test]
    fn completion_base_follows_the_screen() {
        let mut temp = safe_app("transfer-base");
        let app = &mut temp.app;
        app.step = Step::ImportPath;
        assert_eq!(app.completion_base(), app.vm_dir);
        app.step = Step::InjectPaths;
        assert_eq!(
            app.completion_base(),
            home_dir().unwrap_or_else(|| app.work_dir())
        );
        app.step = Step::ExtractDest;
        assert_eq!(app.completion_base(), app.work_dir());
    }

    #[test]
    fn typed_inject_segments_no_longer_resolve_against_the_cwd() {
        let mut temp = safe_app("transfer-typed");
        let app = &mut temp.app;
        // a unique file that only exists in the working folder
        let name = format!("silicon-box-only-in-cwd-{}", std::process::id());
        std::fs::write(app.work_dir().join(&name), "").unwrap();
        if home_dir().as_deref() == Some(app.work_dir().as_path()) {
            return; // nothing to prove when both folders are the same
        }
        app.step = Step::InjectPaths;
        app.inject_input = name.clone();
        app.refresh_completions();
        assert!(
            !app.completions.iter().any(|c| c.ends_with(&name)),
            "typed segments must browse the home folder, not the cwd"
        );
    }

    #[test]
    fn inject_input_is_split_at_the_last_comma() {
        let mut temp = safe_app("transfer-split");
        let app = &mut temp.app;
        app.inject_input = "a, b, c".into();
        assert_eq!(app.inject_split(), ("a, b,".into(), " c".into()));
        app.inject_input = "abc".into();
        assert_eq!(app.inject_split(), (String::new(), "abc".into()));
        assert_eq!(app.inject_completion_input(), "abc");
    }

    #[test]
    fn accepting_completions_fills_the_input() {
        let mut temp = safe_app("transfer-accept");
        let app = &mut temp.app;
        let dir = temp.dir.clone();
        std::fs::create_dir_all(dir.join("work/folder")).unwrap();
        std::fs::create_dir_all(dir.join("vms/folder")).unwrap();
        std::fs::write(dir.join("work/file.txt"), "").unwrap();

        // nothing to accept
        app.completions.clear();
        app.accept_completion();

        // import path
        app.step = Step::ImportPath;
        app.import_input = format!("{}/fo", app.vm_dir.display());
        app.refresh_completions();
        app.accept_completion();
        assert!(app.import_input.ends_with("folder/"));

        // extract destination
        app.step = Step::ExtractDest;
        app.extract_dest = format!("{}/fo", app.work_dir().display());
        app.refresh_completions();
        app.accept_completion();
        assert!(app.extract_dest.ends_with("folder/"));

        // inject: a folder keeps completing, a file ends the entry
        app.step = Step::InjectPaths;
        app.inject_input = format!("{}/fo", app.work_dir().display());
        app.refresh_completions();
        app.accept_completion();
        assert!(app.inject_input.ends_with("folder/"));
        app.inject_input = format!("{}/file", app.work_dir().display());
        app.refresh_completions();
        app.accept_completion();
        assert!(app.inject_input.ends_with("file.txt, "));

        // an entry after a comma keeps the earlier one
        app.inject_input = format!("first, {}/fo", app.work_dir().display());
        app.refresh_completions();
        app.accept_completion();
        assert!(app.inject_input.starts_with("first, "));

        // other screens do nothing
        app.step = Step::Start;
        app.completions = vec!["x".into()];
        app.accept_completion();
    }

    #[test]
    fn extraction_history_is_reloaded_newest_last() {
        let mut temp = safe_app("transfer-history");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        app.found_vm = Some((disk.clone(), 0));
        let registry = app.registry.as_ref().unwrap();
        registry.add_extraction(&disk, "/a", "out", true).unwrap();
        registry.add_extraction(&disk, "/b", "out", false).unwrap();

        app.extract_index = 99;
        app.reload_extractions();
        assert_eq!(app.extractions.len(), 2);
        assert_eq!(app.extractions.last().unwrap().path, "/b");
        assert_eq!(app.extract_index, 1);

        // no history resets the cursor
        app.found_vm = Some((temp.dir.join("other.qcow2"), 0));
        app.reload_extractions();
        assert!(app.extractions.is_empty());
        assert_eq!(app.extract_index, 0);
    }

    #[test]
    fn extract_destination_resolves_against_the_work_dir() {
        let mut temp = safe_app("transfer-dest");
        let app = &mut temp.app;
        app.extract_dest = "  ".into();
        assert_eq!(app.extract_dest_path(), app.work_dir().join("extracted"));
        app.extract_dest = "out".into();
        assert_eq!(app.extract_dest_path(), app.work_dir().join("out"));
        app.extract_dest = "/abs/out".into();
        assert_eq!(app.extract_dest_path(), PathBuf::from("/abs/out"));
    }

    #[test]
    fn request_extract_warns_before_overwriting() {
        let mut temp = safe_app("transfer-request");
        let app = &mut temp.app;
        let target = app.work_dir().join("out/etc");
        std::fs::create_dir_all(&target).unwrap();
        app.extract_path = "/etc".into();
        app.extract_dest = "out".into();
        app.request_extract();
        assert_eq!(app.extract_overwrite, Some(target.display().to_string()));

        // a free destination starts the job
        app.extract_overwrite = None;
        app.extract_path = "/opt".into();
        app.request_extract();
        assert!(app.install.is_some());
        assert!(app.work_dir().join("extract-vm.sh").is_file());
    }

    #[test]
    fn inject_requires_paths() {
        let mut temp = safe_app("transfer-inject");
        let app = &mut temp.app;
        app.inject_items.clear();
        app.start_inject();
        assert!(app.error.as_ref().unwrap().contains("Nothing to inject"));

        let file = temp.dir.join("note.txt");
        std::fs::write(&file, "hi").unwrap();
        app.inject_items = vec![InjectItem {
            path: file.display().to_string(),
            is_dir: false,
            exists: true,
        }];
        app.inject_dest = "/root/inbox".into();
        app.start_inject();
        assert!(app.install.is_some());
        assert!(app.work_dir().join("inject-vm.sh").is_file());
        assert_eq!(app.step, Step::Installing);
    }

    #[test]
    fn extract_rejects_bad_paths_and_starts_jobs() {
        let mut temp = safe_app("transfer-extract");
        let app = &mut temp.app;
        app.extract_path = "relative".into();
        app.start_extract();
        assert!(app.error.as_ref().unwrap().contains("absolute path"));

        app.extract_path = "/home".into();
        app.extract_dest = "out".into();
        app.extract_tail = vec!["old".into()];
        app.start_extract();
        assert!(app.extract_tail.is_empty());
        assert!(app.install.is_some());
        assert!(app.work_dir().join("extract-vm.sh").is_file());
    }

    #[test]
    fn extract_path_keys() {
        let mut temp = safe_app("transfer-path-keys");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        app.found_vm = Some((disk.clone(), 0));
        let registry = app.registry.as_ref().unwrap();
        registry.add_extraction(&disk, "/a", "out-a", true).unwrap();
        registry
            .add_extraction(&disk, "/b", "out-b", false)
            .unwrap();
        app.step = Step::ExtractPath;
        app.reload_extractions();
        app.extract_path = "/home".into();
        app.extract_input_focus = true;

        // typing and deleting
        press(app, KeyCode::Char('x'));
        assert_eq!(app.extract_path, "/homex");
        press(app, KeyCode::Backspace);
        assert_eq!(app.extract_path, "/home");

        // focus the history with Up, walk it, come back with Down
        press(app, KeyCode::Up);
        assert!(!app.extract_input_focus);
        assert_eq!(app.extract_index, 1);
        press(app, KeyCode::Up);
        assert_eq!(app.extract_index, 0);
        press(app, KeyCode::Down);
        assert_eq!(app.extract_index, 1);
        press(app, KeyCode::Down);
        assert!(app.extract_input_focus);

        // Tab toggles too
        press(app, KeyCode::Tab);
        assert!(!app.extract_input_focus);
        press(app, KeyCode::Tab);
        assert!(app.extract_input_focus);

        // delete an entry from the history
        press(app, KeyCode::Tab);
        press(app, KeyCode::Delete);
        assert_eq!(app.extractions.len(), 1);

        // Enter on a history entry fills both fields
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ExtractDest);
        assert_eq!(app.extract_path, "/a");
        assert_eq!(app.extract_dest, "out-a");

        // Enter on a bad typed path complains, a good one moves on
        app.step = Step::ExtractPath;
        app.extract_input_focus = true;
        app.extract_path = "nope".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_some());
        app.extract_path = "/good".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ExtractDest);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::ExtractPath);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::VmMenu);
    }

    #[test]
    fn extract_dest_keys() {
        let mut temp = safe_app("transfer-dest-keys");
        let app = &mut temp.app;
        app.step = Step::ExtractDest;
        app.extract_dest = "out".into();
        app.extract_path = "/etc".into();

        press(app, KeyCode::Char('x'));
        assert_eq!(app.extract_dest, "outx");
        press(app, KeyCode::Backspace);
        assert_eq!(app.extract_dest, "out");
        app.completions = vec!["one".into(), "two".into()];
        app.completion_index = 0;
        press(app, KeyCode::Up);
        assert_eq!(app.completion_index, 1);
        press(app, KeyCode::Down);
        assert_eq!(app.completion_index, 0);
        press(app, KeyCode::Tab);
        assert_eq!(app.extract_dest, "one");
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::ExtractPath);
    }

    #[test]
    fn injection_destination_follows_the_vm_user() {
        let mut temp = safe_app("transfer-inject-dest");
        let app = &mut temp.app;
        app.username = TextInput::new("sibox");
        assert_eq!(app.default_inject_dest(), "/home/sibox/inbox");
        app.username = TextInput::new("root");
        assert_eq!(app.default_inject_dest(), "/root/inbox");
        app.username = TextInput::new("");
        assert_eq!(app.default_inject_dest(), "/root/inbox");
    }

    #[test]
    fn inject_keys_check_then_move_to_the_destination() {
        let mut temp = safe_app("transfer-inject-keys");
        let app = &mut temp.app;
        app.step = Step::InjectPaths;
        app.inject_input.clear();
        app.inject_checked_for.clear();

        press(app, KeyCode::Char('x'));
        assert_eq!(app.inject_input, "x");
        press(app, KeyCode::Backspace);
        assert!(app.inject_input.is_empty());
        app.completions = vec!["one".into(), "two".into()];
        app.completion_index = 0;
        press(app, KeyCode::Up);
        assert_eq!(app.completion_index, 1);
        press(app, KeyCode::Down);
        assert_eq!(app.completion_index, 0);
        press(app, KeyCode::Right);
        assert_eq!(app.inject_input, "one, ", "a file ends the entry");

        // empty input (nothing checked yet for it)
        app.inject_input.clear();
        app.inject_checked_for = "x".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("at least one"));

        // a missing path
        app.inject_input = "/nonexistent/silicon-box".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("do not exist"));

        // an existing one is checked, the second Enter moves on
        let file = temp.dir.join("ok.txt");
        std::fs::write(&file, "hi").unwrap();
        app.inject_input = file.display().to_string();
        press(app, KeyCode::Enter);
        assert!(app.error.is_none());
        assert_eq!(app.inject_items.len(), 1);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::InjectDest);

        // destination editing
        app.inject_dest = "/root".into();
        press(app, KeyCode::Char('x'));
        assert_eq!(app.inject_dest, "/rootx");
        press(app, KeyCode::Backspace);
        assert_eq!(app.inject_dest, "/root");
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::InjectPaths);

        // back out to the VM menu
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::VmMenu);
    }

    #[test]
    fn inject_dest_enter_starts_the_job() {
        let mut temp = safe_app("transfer-inject-dest");
        let app = &mut temp.app;
        app.step = Step::InjectDest;
        app.inject_dest = "/root/inbox".into();
        let file = temp.dir.join("note.txt");
        std::fs::write(&file, "hi").unwrap();
        app.inject_items = vec![InjectItem {
            path: file.display().to_string(),
            is_dir: false,
            exists: true,
        }];
        press(app, KeyCode::Enter);
        assert!(app.install.is_some());
        assert_eq!(app.step, Step::Installing);
    }
}
