//! The shared SSH key screen used by the wizard, Edit and Defaults.

use super::*;

impl App {
    /// Host home folder used for SSH key discovery (overridable in tests).
    pub fn ssh_home_dir(&self) -> PathBuf {
        self.ssh_home.clone().unwrap_or_else(host::ssh_home)
    }

    /// Managed key library folder (overridable in tests).
    pub fn ssh_library_dir(&self) -> PathBuf {
        self.ssh_library
            .clone()
            .unwrap_or_else(host::ssh_library_dir)
    }

    /// All keys that can be imported: the host's `~/.ssh` keys and the
    /// silicon-box managed library.
    pub(super) fn available_ssh_keys(&self) -> Vec<host::SshKeyEntry> {
        host::discover_ssh_keys(&self.ssh_home_dir(), &self.ssh_library_dir())
    }

    /// Number of selectable rows on the SSH key screen: None, Create and
    /// every discovered key.
    pub(super) fn ssh_key_rows(&self) -> usize {
        2 + self.ssh_key_entries.len()
    }

    /// Choice represented by a row of the SSH key screen.
    pub(super) fn ssh_key_choice_at(&self, index: usize) -> SshKeyChoice {
        match index {
            0 => SshKeyChoice::None,
            1 => SshKeyChoice::Create,
            _ => self
                .ssh_key_entries
                .get(index - 2)
                .cloned()
                .map(SshKeyChoice::Import)
                .unwrap_or(SshKeyChoice::None),
        }
    }

    /// Load the key list and preselect the key described by a stored
    /// default setting, if it still exists.
    pub(super) fn load_ssh_key_screen(&mut self, default_value: Option<&str>) {
        self.ssh_key_entries = self.available_ssh_keys();
        self.ssh_key_index = 0;
        self.ssh_key_warning = None;
        self.error = None;
        let Some(default) = default_value.and_then(parse_ssh_key_default) else {
            self.ssh_key = SshKeyChoice::None;
            return;
        };
        match default {
            SshKeyDefault::None => self.ssh_key = SshKeyChoice::None,
            SshKeyDefault::Create => {
                self.ssh_key = SshKeyChoice::Create;
                self.ssh_key_index = 1;
            }
            SshKeyDefault::Import(path) | SshKeyDefault::Managed(path) => {
                if let Some(position) = self
                    .ssh_key_entries
                    .iter()
                    .position(|entry| entry.path == path)
                {
                    self.ssh_key_index = position + 2;
                    self.ssh_key = SshKeyChoice::Import(self.ssh_key_entries[position].clone());
                } else {
                    self.ssh_key = SshKeyChoice::None;
                    self.ssh_key_warning = Some(format!(
                        "Saved SSH key {} is no longer available - choose a key below.",
                        path.display()
                    ));
                }
            }
        }
    }

    /// Resolve the profile's saved SSH key default for the wizard without
    /// opening the screen. A missing saved key is only a warning.
    pub(super) fn apply_default_ssh_key(&mut self) {
        let value = self.profile_value("default_ssh_key");
        self.load_ssh_key_screen(value.as_deref());
    }

    /// Open the shared screen from the given flow.
    pub(super) fn open_ssh_key(&mut self, origin: SshKeyOrigin, default_value: Option<&str>) {
        self.ssh_key_origin = origin;
        self.load_ssh_key_screen(default_value);
        self.step = Step::SshKey;
    }

    /// Open the screen for the New VM wizard using the active profile's
    /// saved default.
    pub(super) fn open_wizard_ssh_key(&mut self) {
        let value = self.profile_value("default_ssh_key");
        self.open_ssh_key(SshKeyOrigin::Wizard, value.as_deref());
    }

    /// Open the screen from the Edit menu (no saved default).
    pub(super) fn open_edit_ssh_key(&mut self) {
        self.open_ssh_key(SshKeyOrigin::Edit, None);
    }

    /// Open the screen from the Defaults editor.
    pub(super) fn open_defaults_ssh_key(&mut self) {
        let value = self.default_value(self.defaults_index);
        self.open_ssh_key(SshKeyOrigin::Defaults, Some(&value));
    }

    /// Convert the selected choice into what the script generator expects.
    pub(super) fn ssh_key_setup(&self) -> Result<generate::SshKeySetup, String> {
        match &self.ssh_key {
            SshKeyChoice::None => Ok(generate::SshKeySetup::None),
            SshKeyChoice::Create => Ok(generate::SshKeySetup::Create),
            SshKeyChoice::Import(entry) => {
                host::read_ssh_key(entry).map(generate::SshKeySetup::from_material)
            }
        }
    }

    pub(super) fn key_ssh_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let total = self.ssh_key_rows();
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.ssh_key_index = (self.ssh_key_index + total - 1) % total;
                self.error = None;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.ssh_key_index = (self.ssh_key_index + 1) % total;
                self.error = None;
            }
            KeyCode::Char('g') => self.ssh_key_index = 0,
            KeyCode::Char('G') => self.ssh_key_index = total - 1,
            KeyCode::Char('n') | KeyCode::Char('N') => self.create_managed_ssh_key(),
            KeyCode::Enter | KeyCode::Char('l') => self.choose_ssh_key(),
            KeyCode::Esc | KeyCode::Char('h') => self.cancel_ssh_key(),
            _ => {}
        }
    }

    /// Create a new key in the silicon-box library and highlight it.
    fn create_managed_ssh_key(&mut self) {
        match host::create_ssh_key(&self.ssh_library_dir()) {
            Ok(entry) => {
                self.ssh_key_entries = self.available_ssh_keys();
                self.ssh_key_index = self
                    .ssh_key_entries
                    .iter()
                    .position(|key| key.path == entry.path)
                    .map(|position| position + 2)
                    .unwrap_or(0);
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
    }

    fn choose_ssh_key(&mut self) {
        let choice = self.ssh_key_choice_at(self.ssh_key_index);
        match self.ssh_key_origin {
            SshKeyOrigin::Wizard => {
                self.ssh_key = choice;
                self.error = None;
                self.step = Step::GuiAsk;
            }
            SshKeyOrigin::Edit => {
                self.ssh_key = choice;
                self.error = None;
                self.apply_ssh_edit();
            }
            SshKeyOrigin::Defaults => {
                let value = choice.default_value();
                let index = self.defaults_index;
                self.store_default(index, &value);
                if self.defaults_profile == self.wizard_profile {
                    self.ssh_key = choice;
                }
                self.error = None;
                self.step = Step::Defaults;
            }
        }
    }

    fn cancel_ssh_key(&mut self) {
        self.error = None;
        match self.ssh_key_origin {
            SshKeyOrigin::Wizard => {
                self.git_ssh_prompt = true;
                self.git_config_prompt = false;
                self.git_ssh = false;
                self.step = Step::GitAsk;
            }
            SshKeyOrigin::Edit => self.step = Step::EditMenu,
            SshKeyOrigin::Defaults => self.step = Step::Defaults,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn logger_entry() -> host::SshKeyEntry {
        host::SshKeyEntry {
            name: "id_ed25519".into(),
            path: PathBuf::from("/home/me/.ssh/id_ed25519"),
            public_path: None,
            comment: Some("me@laptop".into()),
            source: host::SshKeySource::Host,
        }
    }

    #[test]
    fn stored_defaults_parse_and_describe() {
        assert_eq!(parse_ssh_key_default(""), None);
        assert_eq!(parse_ssh_key_default("none"), Some(SshKeyDefault::None));
        assert_eq!(parse_ssh_key_default("create"), Some(SshKeyDefault::Create));
        assert_eq!(
            parse_ssh_key_default("import:/tmp/key"),
            Some(SshKeyDefault::Import(PathBuf::from("/tmp/key")))
        );
        assert_eq!(
            parse_ssh_key_default("managed:/data/key-1/id_ed25519"),
            Some(SshKeyDefault::Managed(PathBuf::from(
                "/data/key-1/id_ed25519"
            )))
        );
        assert_eq!(
            parse_ssh_key_default("/tmp/legacy-key"),
            Some(SshKeyDefault::Import(PathBuf::from("/tmp/legacy-key")))
        );
        assert_eq!(ssh_default_label(""), "(not set)");
        assert!(ssh_default_label("import:/tmp/key").contains("/tmp/key"));
        assert!(ssh_default_label("create").contains("Create"));
    }

    #[test]
    fn choices_encode_back_to_default_values() {
        assert_eq!(SshKeyChoice::None.default_value(), "none");
        assert_eq!(SshKeyChoice::Create.default_value(), "create");
        let entry = logger_entry();
        assert_eq!(
            SshKeyChoice::Import(entry.clone()).default_value(),
            "import:/home/me/.ssh/id_ed25519"
        );
        assert_eq!(
            SshKeyChoice::Import(entry).summary(),
            "id_ed25519 (this machine)"
        );
        let managed = host::SshKeyEntry {
            name: "id_ed25519".into(),
            path: PathBuf::from("/data/key-1/id_ed25519"),
            public_path: None,
            comment: None,
            source: host::SshKeySource::Managed,
        };
        assert_eq!(
            SshKeyChoice::Import(managed.clone()).default_value(),
            "managed:/data/key-1/id_ed25519"
        );
        assert!(
            SshKeyChoice::Import(managed)
                .summary()
                .contains("silicon-box")
        );
    }

    #[test]
    fn screen_rows_resolve_choices() {
        let mut temp = bare_app("ssh-rows");
        let app = &mut temp.app;
        app.ssh_key_entries = vec![logger_entry()];
        assert_eq!(app.ssh_key_rows(), 3);
        assert_eq!(app.ssh_key_choice_at(0), SshKeyChoice::None);
        assert_eq!(app.ssh_key_choice_at(1), SshKeyChoice::Create);
        assert_eq!(
            app.ssh_key_choice_at(2),
            SshKeyChoice::Import(logger_entry())
        );
        assert_eq!(app.ssh_key_choice_at(99), SshKeyChoice::None);
    }

    #[test]
    fn wizard_selection_and_back_to_the_openssh_question() {
        let mut temp = bare_app("ssh-wizard");
        let app = &mut temp.app;
        app.ssh_key_origin = SshKeyOrigin::Wizard;
        app.ssh_key_entries = vec![logger_entry()];
        app.step = Step::SshKey;

        press(app, KeyCode::Down);
        assert_eq!(app.ssh_key_index, 1);
        press(app, KeyCode::Down);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::GuiAsk);
        assert_eq!(app.ssh_key, SshKeyChoice::Import(logger_entry()));

        app.step = Step::SshKey;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::GitAsk);
        assert!(app.git_ssh_prompt);
        assert!(!app.git_ssh);
    }

    #[test]
    fn back_returns_to_edit_and_defaults() {
        let mut temp = temp_app("ssh-back");
        let app = &mut temp.app;
        app.step = Step::SshKey;
        app.ssh_key_origin = SshKeyOrigin::Edit;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);

        app.step = Step::SshKey;
        app.ssh_key_origin = SshKeyOrigin::Defaults;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Defaults);
    }

    #[test]
    fn defaults_selection_stores_the_setting() {
        let mut temp = temp_app("ssh-defaults");
        let app = &mut temp.app;
        app.defaults_profile = None;
        app.defaults_index = DEFAULT_KEYS.len() - 1;
        app.ssh_key_origin = SshKeyOrigin::Defaults;
        app.ssh_key_entries = vec![logger_entry()];
        app.step = Step::SshKey;

        press(app, KeyCode::Down);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Defaults);
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("default_ssh_key")
                .as_deref(),
            Some("create")
        );
    }

    #[test]
    fn missing_saved_default_warns_and_falls_back() {
        let mut temp = bare_app("ssh-missing");
        let app = &mut temp.app;
        app.ssh_home = Some(temp.dir.join("home"));
        app.ssh_library = Some(temp.dir.join("library"));
        std::fs::create_dir_all(app.ssh_home.as_ref().unwrap().join(".ssh")).unwrap();
        let key_path = app.ssh_home.as_ref().unwrap().join(".ssh/id_ed25519");
        std::fs::write(
            &key_path,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();
        let expected = host::SshKeyEntry {
            name: "id_ed25519".into(),
            path: key_path.clone(),
            public_path: None,
            comment: None,
            source: host::SshKeySource::Host,
        };
        app.load_ssh_key_screen(Some("import:/no/such/key"));
        assert_eq!(app.ssh_key, SshKeyChoice::None);
        assert_eq!(app.ssh_key_index, 0);
        assert!(
            app.ssh_key_warning
                .as_deref()
                .unwrap()
                .contains("no longer available")
        );

        app.load_ssh_key_screen(Some("create"));
        assert_eq!(app.ssh_key, SshKeyChoice::Create);
        assert_eq!(app.ssh_key_index, 1);

        app.load_ssh_key_screen(Some(&format!("import:{}", key_path.display())));
        assert_eq!(app.ssh_key, SshKeyChoice::Import(expected));
        assert_eq!(app.ssh_key_index, 2);
        assert!(app.ssh_key_warning.is_none());
    }
}
