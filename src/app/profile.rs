//! Profiles and the Defaults editor.

use super::*;

/// Insert every missing language preset; existing names are kept.
pub(super) fn restore_presets(registry: &registry::Registry) -> usize {
    let existing: Vec<String> = registry
        .profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|profile| profile.name.to_lowercase())
        .collect();
    let mut added = 0;
    for preset in profiles::PRESETS {
        let name = preset.name();
        if existing
            .iter()
            .any(|existing| *existing == name.to_lowercase())
        {
            continue;
        }
        let Ok(id) = registry.add_profile(&name) else {
            continue;
        };
        for (key, _) in DEFAULT_KEYS {
            if let Some(value) = registry.setting(key) {
                let _ = registry.set_profile_setting(id, key, &value);
            }
        }
        let _ = registry.set_profile_setting(id, "default_disk", preset.disk);
        let _ = registry.set_profile_setting(id, "default_ram", preset.ram);
        let _ = registry.set_profile_setting(id, "default_packages", preset.packages);
        added += 1;
    }
    added
}

impl App {
    pub(super) fn reset_defaults(&mut self) {
        if let Some(registry) = &self.registry {
            match self.defaults_profile {
                Some(id) => {
                    let _ = registry.clear_profile_settings(id);
                }
                None => {
                    for (key, _) in DEFAULT_KEYS {
                        let _ = registry.remove_setting(key);
                    }
                }
            }
        }
        if self.defaults_profile == self.wizard_profile {
            self.apply_profile_to_wizard();
        }
    }

    pub fn default_value(&self, index: usize) -> String {
        let key = DEFAULT_KEYS[index].0;
        let registry = match &self.registry {
            Some(registry) => registry,
            None => return String::new(),
        };
        match self.defaults_profile {
            Some(id) => registry.profile_setting(id, key).unwrap_or_default(),
            None => registry.setting(key).unwrap_or_default(),
        }
    }

    pub(super) fn store_default(&self, index: usize, value: &str) {
        let Some(registry) = &self.registry else {
            return;
        };
        let key = DEFAULT_KEYS[index].0;
        match self.defaults_profile {
            Some(id) => {
                let _ = registry.set_profile_setting(id, key, value);
            }
            None => {
                let _ = registry.set_setting(key, value);
            }
        }
    }

    /// Heading of the Defaults editor for the profile being edited.
    pub fn defaults_scope_name(&self) -> String {
        match self.defaults_profile {
            Some(id) => self
                .profile_name(id)
                .unwrap_or_else(|| "Profile".to_string()),
            None => profiles::GENERIC_NAME.to_string(),
        }
    }

    pub fn profile_name(&self, id: i64) -> Option<String> {
        self.profiles
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.name.clone())
    }

    /// Profiles grouped into rows: preset pairs share one row per language.
    pub fn profile_rows(&self) -> Vec<profiles::ProfileRow<i64>> {
        let entries: Vec<(i64, String)> = self
            .profiles
            .iter()
            .map(|profile| (profile.id, profile.name.clone()))
            .collect();
        profiles::group_profiles(&entries)
    }

    /// Variant currently shown for a preset row; defaults to the Profile
    /// stats setting and falls back to whichever member still exists.
    pub fn profile_row_variant(
        &self,
        row: &profiles::ProfileRow<i64>,
    ) -> Option<profiles::Variant> {
        let language = row.language?;
        let wanted = self
            .profile_variants
            .get(language)
            .copied()
            .unwrap_or(self.stats_mode);
        if row.member(wanted).is_some() {
            Some(wanted)
        } else {
            let other = wanted.toggled();
            row.member(other).map(|_| other)
        }
    }

    /// Registry profile id represented by a row in its current variant.
    pub fn profile_row_id(&self, row: &profiles::ProfileRow<i64>) -> Option<i64> {
        if !row.is_pair() {
            return row.min;
        }
        self.profile_row_variant(row)
            .and_then(|variant| row.member(variant))
    }

    /// Value of a default key in a profile scope (`None` = Generic Default).
    pub fn profile_setting_for(&self, profile: Option<i64>, key: &str) -> Option<String> {
        let registry = self.registry.as_ref()?;
        match profile {
            Some(id) => registry.profile_setting(id, key),
            None => registry.setting(key),
        }
    }

    /// Switch a paired row to its other variant, when both members exist.
    pub(super) fn toggle_profile_row(&mut self, row: &profiles::ProfileRow<i64>) {
        let Some(language) = row.language else {
            return;
        };
        if !row.has_both() {
            return;
        }
        let current = self.profile_row_variant(row).unwrap_or(self.stats_mode);
        self.profile_variants
            .insert(language.to_string(), current.toggled());
    }

    pub(super) fn refresh_profiles(&mut self) {
        self.profiles = self
            .registry
            .as_ref()
            .and_then(|registry| registry.profiles().ok())
            .unwrap_or_default();
        let menu_len = self.profiles_menu_len();
        if self.profile_index >= menu_len {
            self.profile_index = menu_len - 1;
        }
        if self.profile_select_index > self.profile_rows().len() {
            self.profile_select_index = 0;
        }
        let ids: Vec<i64> = self.profiles.iter().map(|profile| profile.id).collect();
        if self.defaults_profile.is_some_and(|id| !ids.contains(&id)) {
            self.defaults_profile = None;
        }
        if self.wizard_profile.is_some_and(|id| !ids.contains(&id)) {
            self.wizard_profile = None;
        }
        if self.last_profile.is_some_and(|id| !ids.contains(&id)) {
            self.last_profile = None;
        }
    }

    /// Generic Default, one row per profile/language, then New profile,
    /// Restore presets and Back.
    pub(super) fn profiles_menu_len(&self) -> usize {
        self.profile_rows().len() + 4
    }

    /// Add the language presets the first time the app runs.
    pub fn ensure_presets(&mut self) {
        let Some(registry) = &self.registry else {
            return;
        };
        if registry.setting("profiles_seeded").is_some() {
            return;
        }
        restore_presets(registry);
        let _ = registry.set_setting("profiles_seeded", "1");
        self.refresh_profiles();
    }

    pub(super) fn restore_presets(&mut self) {
        if let Some(registry) = &self.registry {
            let added = restore_presets(registry);
            self.notice = Some(format!("{added} language preset(s) restored."));
        }
        self.refresh_profiles();
    }

    /// Copy a seed into a profile, replacing its stored values.
    pub(super) fn seed_profile(&self, id: i64, seed: ProfileSeed) {
        let Some(registry) = &self.registry else {
            return;
        };
        let from = match seed {
            ProfileSeed::Empty => {
                let _ = registry.clear_profile_settings(id);
                return;
            }
            ProfileSeed::Generic => None,
            ProfileSeed::Profile(source) => Some(source),
        };
        if from == Some(id) {
            // copying a profile onto itself would wipe it
            return;
        }
        let keys: Vec<&str> = DEFAULT_KEYS.iter().map(|(key, _)| *key).collect();
        let _ = registry.copy_settings_to_profile(from, id, &keys);
    }

    pub(super) fn create_profile(&mut self, name: &str, seed: ProfileSeed) {
        let Some(registry) = &self.registry else {
            return;
        };
        let id = match registry.add_profile(name) {
            Ok(id) => id,
            Err(err) => {
                self.error = Some(format!("failed to save profile: {err}"));
                return;
            }
        };
        self.seed_profile(id, seed);
        self.refresh_profiles();
        self.error = None;
        self.defaults_profile = Some(id);
        self.defaults_index = 0;
        self.step = Step::Defaults;
    }

    pub(super) fn open_profile_defaults(&mut self, index: usize) {
        self.defaults_profile = if index == 0 {
            None
        } else {
            let rows = self.profile_rows();
            rows.get(index - 1).and_then(|row| self.profile_row_id(row))
        };
        self.defaults_index = 0;
        self.error = None;
        self.notice = None;
        self.step = Step::Defaults;
    }

    pub(super) fn seed_options(&self) -> Vec<ProfileSeed> {
        let mut options = vec![ProfileSeed::Generic];
        options.extend(
            self.profiles
                .iter()
                .map(|profile| ProfileSeed::Profile(profile.id)),
        );
        options.push(ProfileSeed::Empty);
        options
    }

    pub fn seed_label(&self) -> String {
        match self.profile_seed {
            ProfileSeed::Generic => profiles::GENERIC_NAME.to_string(),
            ProfileSeed::Profile(id) => self
                .profile_name(id)
                .unwrap_or_else(|| "Profile".to_string()),
            ProfileSeed::Empty => "Empty (app defaults)".to_string(),
        }
    }

    pub(super) fn cycle_seed(&mut self, forward: bool) {
        let options = self.seed_options();
        let current = options
            .iter()
            .position(|option| *option == self.profile_seed)
            .unwrap_or(0);
        let next = if forward {
            (current + 1) % options.len()
        } else {
            (current + options.len() - 1) % options.len()
        };
        self.profile_seed = options[next];
    }

    pub(super) fn submit_profile_name(&mut self) {
        let name = self.profile_name_input.trim().to_string();
        if name.is_empty() {
            self.error = Some("Enter a profile name.".into());
            return;
        }
        if profiles::is_reserved(&name) {
            self.error = Some(format!("\"{}\" is reserved.", profiles::GENERIC_NAME));
            return;
        }
        if let Some(existing) = self
            .registry
            .as_ref()
            .and_then(|registry| registry.profile_id_by_name(&name))
        {
            self.profile_conflict = Some(ProfileConflict {
                name,
                existing,
                seed: self.profile_seed,
            });
            self.error = None;
            self.step = Step::ProfileConflict;
            return;
        }
        self.create_profile(&name, self.profile_seed);
    }

    /// Name the conflict prompt would use for "add a version".
    pub fn conflict_version_name(&self) -> String {
        match &self.profile_conflict {
            Some(conflict) => {
                let existing: Vec<String> = self
                    .profiles
                    .iter()
                    .map(|profile| profile.name.clone())
                    .collect();
                profiles::next_version_name(existing.iter().map(String::as_str), &conflict.name)
            }
            None => String::new(),
        }
    }

    pub(super) fn resolve_profile_conflict(&mut self, overwrite: bool) {
        let Some(conflict) = self.profile_conflict.clone() else {
            return;
        };
        if overwrite {
            self.seed_profile(conflict.existing, conflict.seed);
            self.refresh_profiles();
            self.profile_conflict = None;
            self.defaults_profile = Some(conflict.existing);
            self.defaults_index = 0;
            self.step = Step::Defaults;
            return;
        }
        let name = self.conflict_version_name();
        self.profile_conflict = None;
        self.create_profile(&name, conflict.seed);
    }

    pub(super) fn key_defaults(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                let total = DEFAULT_KEYS.len() + 2;
                self.defaults_index = (self.defaults_index + total - 1) % total;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                let total = DEFAULT_KEYS.len() + 2;
                self.defaults_index = (self.defaults_index + 1) % total;
            }
            KeyCode::Enter | KeyCode::Char('l') => {
                if self.defaults_index < DEFAULT_KEYS.len() {
                    if DEFAULT_KEYS[self.defaults_index].0 == "default_ssh_key" {
                        self.open_defaults_ssh_key();
                        return;
                    }
                    self.default_edit_masked = self.defaults_index == 4;
                    let current = self.default_value(self.defaults_index);
                    self.default_edit_input = if self.default_edit_masked {
                        String::new()
                    } else {
                        current
                    };
                    self.step = Step::DefaultEdit;
                } else if self.defaults_index == DEFAULT_KEYS.len() {
                    self.reset_defaults();
                    self.step = Step::Defaults;
                } else {
                    self.step = Step::Profiles;
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Profiles,
            _ => {}
        }
    }
    pub(super) fn key_default_edit(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => self.default_edit_input.push(c),
            KeyCode::Backspace => {
                self.default_edit_input.pop();
            }
            KeyCode::Enter => {
                self.store_default(self.defaults_index, &self.default_edit_input);
                if self.defaults_profile == self.wizard_profile {
                    let input = self.default_edit_input.trim().to_string();
                    match self.defaults_index {
                        0 => self.disk_input = self.default_edit_input.clone(),
                        1 => self.memory_input = self.default_edit_input.clone(),
                        3 => self.username = TextInput::new(&self.default_edit_input),
                        4 => self.password = TextInput::new(&self.default_edit_input),
                        5 => self.packages_input = self.default_edit_input.clone(),
                        6 => {
                            let old = self.vm_dir.clone();
                            let new = if input.is_empty() {
                                default_vm_dir()
                            } else {
                                PathBuf::from(&input)
                            };
                            self.vm_dir = new.clone();
                            self.move_iso_between(&old, &new);
                        }
                        7 => self.extract_command = self.default_edit_input.clone(),
                        9 => self.extract_dest = self.default_edit_input.clone(),
                        8 => {
                            let old = self.iso_dir.clone();
                            let new = if input.is_empty() {
                                generate::default_iso_dir()
                            } else {
                                PathBuf::from(&input)
                            };
                            self.iso_dir = new.clone();
                            self.move_iso_between(&old, &new);
                        }
                        // the AI tool default is applied when the tool list loads
                        _ => {}
                    }
                }
                self.step = Step::Defaults;
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Defaults,
            _ => {}
        }
    }
    pub(super) fn key_profiles(&mut self, key: KeyEvent) {
        let code = key.code;
        {
            let rows = self.profile_rows();
            let row_count = rows.len();
            let menu_len = row_count + 4;
            let new_index = row_count + 1;
            let restore_index = row_count + 2;
            let selected_row = self
                .profile_index
                .checked_sub(1)
                .and_then(|index| rows.get(index))
                .cloned();
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.profile_index = (self.profile_index + menu_len - 1) % menu_len;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.profile_index = (self.profile_index + 1) % menu_len;
                }
                KeyCode::Left | KeyCode::Right
                    if selected_row.is_some() && self.confirm_profile_remove.is_none() =>
                {
                    if let Some(row) = &selected_row {
                        self.toggle_profile_row(row);
                    }
                }
                KeyCode::Char('g') => self.profile_index = 0,
                KeyCode::Char('G') => self.profile_index = menu_len - 1,
                KeyCode::Char('y') | KeyCode::Char('Y')
                    if self.confirm_profile_remove.is_some() =>
                {
                    if let (Some(id), Some(registry)) =
                        (self.confirm_profile_remove, &self.registry)
                    {
                        let _ = registry.remove_profile(id);
                    }
                    self.confirm_profile_remove = None;
                    self.refresh_profiles();
                }
                KeyCode::Char('n') | KeyCode::Char('N')
                    if self.confirm_profile_remove.is_some() =>
                {
                    self.confirm_profile_remove = None;
                }
                KeyCode::Char('d') | KeyCode::Char('D') if selected_row.is_some() => {
                    if let Some(row) = &selected_row {
                        if let Some(id) = self.profile_row_id(row) {
                            self.confirm_profile_remove = Some(id);
                        }
                    }
                }
                KeyCode::Char('n') | KeyCode::Char('N')
                    if self.confirm_profile_remove.is_none() =>
                {
                    self.profile_name_input.clear();
                    self.profile_seed = if self.profile_index == 0 {
                        ProfileSeed::Generic
                    } else {
                        selected_row
                            .as_ref()
                            .and_then(|row| self.profile_row_id(row))
                            .map(ProfileSeed::Profile)
                            .unwrap_or(ProfileSeed::Generic)
                    };
                    self.error = None;
                    self.step = Step::ProfileName;
                }
                KeyCode::Enter | KeyCode::Char('l') => {
                    if self.profile_index == 0 || self.profile_index <= row_count {
                        self.open_profile_defaults(self.profile_index);
                    } else if self.profile_index == new_index {
                        self.profile_name_input.clear();
                        self.profile_seed = ProfileSeed::Generic;
                        self.error = None;
                        self.step = Step::ProfileName;
                    } else if self.profile_index == restore_index {
                        self.restore_presets();
                    } else {
                        self.step = Step::Settings;
                    }
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Settings,
                _ => {}
            }
        }
    }
    pub(super) fn key_profile_select(&mut self, key: KeyEvent) {
        let code = key.code;
        {
            let rows = self.profile_rows();
            let total = rows.len() + 1;
            let selected_row = self
                .profile_select_index
                .checked_sub(1)
                .and_then(|index| rows.get(index))
                .cloned();
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.profile_select_index = (self.profile_select_index + total - 1) % total;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.profile_select_index = (self.profile_select_index + 1) % total;
                }
                KeyCode::Left | KeyCode::Right if selected_row.is_some() => {
                    if let Some(row) = &selected_row {
                        self.toggle_profile_row(row);
                    }
                }
                KeyCode::Char('g') => self.profile_select_index = 0,
                KeyCode::Char('G') => self.profile_select_index = total - 1,
                KeyCode::Enter | KeyCode::Char('l') => {
                    self.choose_profile(self.profile_select_index);
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
                _ => {}
            }
        }
    }
    pub(super) fn key_profile_name(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.profile_name_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.profile_name_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.profile_name_input.pop();
                self.error = None;
            }
            KeyCode::Tab => self.cycle_seed(true),
            KeyCode::BackTab => self.cycle_seed(false),
            KeyCode::Enter => self.submit_profile_name(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Profiles,
            _ => {}
        }
    }
    pub(super) fn key_profile_conflict(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('o') | KeyCode::Char('O') => self.resolve_profile_conflict(true),
            KeyCode::Char('v') | KeyCode::Char('V') => self.resolve_profile_conflict(false),
            KeyCode::Esc | KeyCode::Char('h') => {
                self.profile_conflict = None;
                self.step = Step::ProfileName;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    /// An app with one profile ("Rust") and a global RAM default.
    fn profile_app(name: &str) -> (TempApp, i64) {
        let mut temp = temp_app(name);
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        let id = registry.add_profile("Rust").unwrap();
        registry
            .set_profile_setting(id, "default_disk", "30")
            .unwrap();
        registry.set_setting("default_ram", "8").unwrap();
        app.refresh_profiles();
        (temp, id)
    }

    #[test]
    fn presets_fill_in_the_missing_profiles() {
        let mut temp = temp_app("profile-presets");
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        registry.set_setting("default_user", "sibox").unwrap();
        assert_eq!(restore_presets(registry), profiles::PRESETS.len());
        // a second run adds nothing
        assert_eq!(restore_presets(registry), 0);
        let saved = registry.profiles().unwrap();
        assert_eq!(saved.len(), profiles::PRESETS.len());
        let preset = profiles::PRESETS[0];
        let seeded = saved.iter().find(|p| p.name == preset.name()).unwrap();
        assert_eq!(
            registry.profile_setting(seeded.id, "default_disk"),
            Some(preset.disk.to_string())
        );
        assert_eq!(
            registry.profile_setting(seeded.id, "default_user"),
            Some("sibox".into())
        );
    }

    #[test]
    fn ensure_presets_runs_once() {
        let mut bare = bare_app("profile-ensure-bare");
        bare.app.ensure_presets(); // no registry: does nothing
        assert!(bare.app.profiles.is_empty());

        let mut temp = temp_app("profile-ensure");
        let app = &mut temp.app;
        app.ensure_presets();
        let count = app.profiles.len();
        assert_eq!(count, profiles::PRESETS.len());
        app.ensure_presets();
        assert_eq!(app.profiles.len(), count);
    }

    #[test]
    fn defaults_are_read_and_stored_per_scope() {
        let (mut temp, id) = profile_app("profile-defaults");
        let app = &mut temp.app;

        app.defaults_profile = None;
        assert_eq!(app.default_value(1), "8");
        app.store_default(0, "42");
        assert_eq!(
            app.registry.as_ref().unwrap().setting("default_disk"),
            Some("42".into())
        );
        assert_eq!(app.default_value(0), "42");
        assert_eq!(app.defaults_scope_name(), profiles::GENERIC_NAME);

        app.defaults_profile = Some(id);
        app.store_default(1, "16");
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram"),
            Some("16".into())
        );
        assert_eq!(app.default_value(1), "16");
        assert_eq!(app.defaults_scope_name(), "Rust");

        // unknown profile id falls back
        app.defaults_profile = Some(999);
        assert_eq!(app.defaults_scope_name(), "Profile");
        assert_eq!(app.default_value(0), "");

        // no registry at all
        let mut bare = bare_app("profile-defaults-bare");
        let app = &mut bare.app;
        assert_eq!(app.default_value(0), "");
        app.store_default(0, "x"); // returns quietly
    }

    #[test]
    fn reset_defaults_clears_the_right_scope() {
        let (mut temp, id) = profile_app("profile-reset");
        let app = &mut temp.app;
        app.wizard_profile = Some(id);
        app.defaults_profile = Some(id);
        app.registry
            .as_ref()
            .unwrap()
            .set_profile_setting(id, "default_ram", "9")
            .unwrap();
        app.reset_defaults();
        assert!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram")
                .is_none()
        );
        // the wizard fields were re-filled from the profile
        assert_eq!(app.memory_input, INITIAL_RAM);

        app.defaults_profile = None;
        app.registry
            .as_ref()
            .unwrap()
            .set_setting("default_disk", "10")
            .unwrap();
        app.reset_defaults();
        assert!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("default_disk")
                .is_none()
        );
    }

    #[test]
    fn refresh_profiles_clamps_the_cursors() {
        let (mut temp, id) = profile_app("profile-refresh");
        let app = &mut temp.app;
        app.profile_index = 99;
        app.profile_select_index = 99;
        app.defaults_profile = Some(999);
        app.wizard_profile = Some(999);
        app.last_profile = Some(999);
        app.refresh_profiles();
        assert_eq!(app.profile_index, app.profiles.len() + 3);
        assert_eq!(app.profile_select_index, 0);
        assert_eq!(app.defaults_profile, None);
        assert_eq!(app.wizard_profile, None);
        assert_eq!(app.last_profile, None);
        assert_eq!(app.profile_name(id).unwrap(), "Rust");
        assert_eq!(app.profile_name(999), None);
    }

    #[test]
    fn seeds_copy_or_clear_settings() {
        let (mut temp, id) = profile_app("profile-seeds");
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        let other = registry.add_profile("Go").unwrap();
        registry
            .set_profile_setting(other, "default_ram", "2")
            .unwrap();
        app.refresh_profiles();

        app.seed_profile(id, ProfileSeed::Profile(other));
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram"),
            Some("2".into())
        );

        app.seed_profile(id, ProfileSeed::Empty);
        assert!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram")
                .is_none()
        );

        app.seed_profile(id, ProfileSeed::Generic);
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram"),
            Some("8".into())
        );

        // copying onto itself would wipe the profile: skipped
        app.seed_profile(id, ProfileSeed::Profile(id));
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .profile_setting(id, "default_ram"),
            Some("8".into())
        );

        // no registry: quietly ignored
        let bare = bare_app("profile-seeds-bare");
        bare.app.seed_profile(1, ProfileSeed::Generic);
    }

    #[test]
    fn profile_names_are_checked_and_conflicts_resolved() {
        let (mut temp, id) = profile_app("profile-names");
        let app = &mut temp.app;

        app.profile_name_input = "  ".into();
        app.submit_profile_name();
        assert!(app.error.as_ref().unwrap().contains("Enter a profile name"));

        app.profile_name_input = profiles::GENERIC_NAME.into();
        app.submit_profile_name();
        assert!(app.error.as_ref().unwrap().contains("reserved"));

        app.profile_name_input = "rust".into();
        app.submit_profile_name();
        assert_eq!(app.step, Step::ProfileConflict);
        assert_eq!(app.conflict_version_name(), "rust v2");
        app.resolve_profile_conflict(false);
        assert_eq!(app.step, Step::Defaults);
        assert!(app.profiles.iter().any(|p| p.name == "rust v2"));

        // overwrite keeps the original profile
        app.step = Step::ProfileName;
        app.profile_name_input = "Rust".into();
        app.submit_profile_name();
        app.resolve_profile_conflict(true);
        assert_eq!(app.defaults_profile, Some(id));
        assert_eq!(app.profiles.len(), 2);

        // no pending conflict: nothing happens
        app.profile_conflict = None;
        app.resolve_profile_conflict(true);
        assert_eq!(app.profiles.len(), 2);
        assert_eq!(app.conflict_version_name(), "");
    }

    #[test]
    fn seeds_cycle_through_generic_profiles_and_empty() {
        let (mut temp, id) = profile_app("profile-cycle");
        let app = &mut temp.app;
        assert_eq!(app.seed_options().len(), 3);
        app.profile_seed = ProfileSeed::Generic;
        assert_eq!(app.seed_label(), profiles::GENERIC_NAME);
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Profile(id));
        assert_eq!(app.seed_label(), "Rust");
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Empty);
        assert!(app.seed_label().contains("Empty"));
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Generic);
        app.cycle_seed(false);
        assert_eq!(app.profile_seed, ProfileSeed::Empty);
    }

    #[test]
    fn defaults_screen_keys() {
        let (mut temp, id) = profile_app("profile-defaults-keys");
        let app = &mut temp.app;
        app.step = Step::Defaults;
        app.defaults_profile = Some(id);
        app.wizard_profile = Some(id);
        let total = DEFAULT_KEYS.len() + 2;

        press(app, KeyCode::Up);
        assert_eq!(app.defaults_index, total - 1);
        press(app, KeyCode::Char('j'));
        assert_eq!(app.defaults_index, 0);

        // edit a plain value
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::DefaultEdit);
        assert_eq!(app.default_edit_input, "30");

        // edit the masked password (index 4)
        app.step = Step::Defaults;
        app.defaults_index = 4;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::DefaultEdit);
        assert!(app.default_edit_masked);
        assert!(app.default_edit_input.is_empty());

        // reset and back entries
        app.step = Step::Defaults;
        app.defaults_index = DEFAULT_KEYS.len();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Defaults);
        app.defaults_index = DEFAULT_KEYS.len() + 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Profiles);
        app.step = Step::Defaults;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Profiles);
    }

    #[test]
    fn default_edit_syncs_the_wizard_fields() {
        let (mut temp, id) = profile_app("profile-default-edit");
        let app = &mut temp.app;
        app.defaults_profile = Some(id);
        app.wizard_profile = Some(id);
        app.step = Step::DefaultEdit;

        let cases = [
            (0, app.disk_input.clone()),
            (1, app.memory_input.clone()),
            (3, app.username.value.clone()),
            (4, app.password.value.clone()),
            (5, app.packages_input.clone()),
            (7, app.extract_command.clone()),
            (9, app.extract_dest.clone()),
        ];
        for (index, before) in cases {
            app.defaults_index = index;
            app.default_edit_input = format!("{before}x");
            press(app, KeyCode::Enter);
            assert_eq!(app.step, Step::Defaults);
            app.step = KeycodeStep::back();
            app.step = Step::DefaultEdit;
        }

        // vm folder and ISO folder move the files
        app.defaults_index = 6;
        app.default_edit_input = temp.dir.join("new-vms").display().to_string();
        press(app, KeyCode::Enter);
        assert_eq!(app.vm_dir, temp.dir.join("new-vms"));
        app.step = Step::DefaultEdit;
        app.defaults_index = 8;
        app.default_edit_input = temp.dir.join("new-iso").display().to_string();
        press(app, KeyCode::Enter);
        assert_eq!(app.iso_dir, temp.dir.join("new-iso"));

        // empty input falls back to the platform defaults
        app.step = Step::DefaultEdit;
        app.defaults_index = 6;
        app.default_edit_input.clear();
        press(app, KeyCode::Enter);
        assert_eq!(app.vm_dir, default_vm_dir());

        // characters, backspace and escape
        app.step = Step::DefaultEdit;
        app.default_edit_input = "ab".into();
        press(app, KeyCode::Char('c'));
        assert_eq!(app.default_edit_input, "abc");
        press(app, KeyCode::Backspace);
        assert_eq!(app.default_edit_input, "ab");
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Defaults);
    }

    // small helper so the loop above reads clearly
    struct KeycodeStep;
    impl KeycodeStep {
        fn back() -> Step {
            Step::Defaults
        }
    }

    #[test]
    fn profiles_menu_keys() {
        let (mut temp, id) = profile_app("profile-menu");
        let app = &mut temp.app;
        app.step = Step::Profiles;
        app.profile_index = 0;
        let menu_len = app.profiles_menu_len();
        assert_eq!(menu_len, 5);

        press(app, KeyCode::Up);
        assert_eq!(app.profile_index, menu_len - 1);
        press(app, KeyCode::Down);
        assert_eq!(app.profile_index, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.profile_index, menu_len - 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.profile_index, 0);

        // generic defaults
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Defaults);
        assert_eq!(app.defaults_profile, None);

        // a profile's defaults
        app.step = Step::Profiles;
        app.profile_index = 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.defaults_profile, Some(id));

        // new profile
        app.step = Step::Profiles;
        app.profile_index = 2;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ProfileName);
        assert_eq!(app.profile_seed, ProfileSeed::Generic);

        // new profile seeded from the highlighted one
        app.step = Step::Profiles;
        app.profile_index = 1;
        press(app, KeyCode::Char('n'));
        assert_eq!(app.step, Step::ProfileName);
        assert_eq!(app.profile_seed, ProfileSeed::Profile(id));

        // restore presets
        app.step = Step::Profiles;
        app.profile_index = 3;
        press(app, KeyCode::Enter);
        assert!(app.notice.as_ref().unwrap().contains("restored"));

        // back (the last entry)
        app.profile_index = app.profiles_menu_len() - 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Settings);

        // delete asks first (the list now also holds the restored presets)
        let rust = app.profiles.iter().find(|p| p.name == "Rust").unwrap().id;
        app.step = Step::Profiles;
        let rows = app.profile_rows();
        app.profile_index = rows.iter().position(|row| row.contains(rust)).unwrap() + 1;
        press(app, KeyCode::Char('d'));
        assert_eq!(app.confirm_profile_remove, Some(rust));
        press(app, KeyCode::Char('n'));
        assert!(app.confirm_profile_remove.is_none());
        press(app, KeyCode::Char('D'));
        press(app, KeyCode::Char('y'));
        assert!(app.confirm_profile_remove.is_none());
        assert!(!app.profiles.iter().any(|p| p.id == rust));

        app.step = Step::Profiles;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Settings);
    }

    #[test]
    fn profile_select_keys() {
        let (mut temp, id) = profile_app("profile-select");
        let app = &mut temp.app;
        app.step = Step::ProfileSelect;
        app.profile_select_index = 0;
        app.free_disk_gib = None;

        press(app, KeyCode::Up);
        assert_eq!(app.profile_select_index, 1);
        press(app, KeyCode::Down);
        assert_eq!(app.profile_select_index, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.profile_select_index, 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.profile_select_index, 0);

        // choosing the profile pre-fills the wizard
        press(app, KeyCode::Char('j'));
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::DiskSize);
        assert_eq!(app.wizard_profile, Some(id));
        assert_eq!(app.disk_input, "30");
        assert_eq!(
            app.registry.as_ref().unwrap().setting("last_profile"),
            Some(id.to_string())
        );

        // generic default clears the remembered profile
        app.step = Step::ProfileSelect;
        app.profile_select_index = 0;
        app.free_disk_gib = None;
        press(app, KeyCode::Enter);
        assert_eq!(app.wizard_profile, None);
        assert!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("last_profile")
                .is_none()
        );

        app.step = Step::ProfileSelect;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Start);
    }

    #[test]
    fn profile_pairs_toggle_variant_with_left_right() {
        let mut temp = temp_app("profile-pair-toggle");
        let app = &mut temp.app;
        {
            let registry = app.registry.as_ref().unwrap();
            registry.set_setting("default_user", "sibox").unwrap();
            restore_presets(registry);
        }
        app.refresh_profiles();
        app.system_ram_gib = Some(64);
        app.stats_mode = profiles::Variant::Recommended;
        app.start_new_vm();
        app.free_disk_gib = Some(64);

        let min_id = app
            .profiles
            .iter()
            .find(|profile| profile.name == "Rust (min)")
            .unwrap()
            .id;
        let rec_id = app
            .profiles
            .iter()
            .find(|profile| profile.name == "Rust (recommended)")
            .unwrap()
            .id;
        let rows = app.profile_rows();
        let rust_index = rows
            .iter()
            .position(|row| row.language == Some("Rust"))
            .unwrap()
            + 1;
        app.profile_select_index = rust_index;
        assert_eq!(app.step, Step::ProfileSelect);
        assert_eq!(
            app.profile_row_variant(&rows[rust_index - 1]),
            Some(profiles::Variant::Recommended)
        );

        // left switches only the selected row to min; Enter picks that profile
        press(app, KeyCode::Left);
        assert_eq!(app.profile_select_index, rust_index);
        assert_eq!(
            app.profile_row_variant(&rows[rust_index - 1]),
            Some(profiles::Variant::Min)
        );
        press(app, KeyCode::Enter);
        assert_eq!(app.wizard_profile, Some(min_id));
        assert_eq!(app.disk_input, "10");
        assert_eq!(app.memory_input, "4");

        // the next wizard starts from the Profile stats setting again
        app.step = Step::Start;
        app.start_new_vm();
        app.free_disk_gib = Some(64);
        assert_eq!(app.step, Step::ProfileSelect);
        assert_eq!(app.profile_select_index, rust_index);
        assert_eq!(
            app.profile_row_variant(&rows[rust_index - 1]),
            Some(profiles::Variant::Recommended)
        );
        press(app, KeyCode::Enter);
        assert_eq!(app.wizard_profile, Some(rec_id));
        assert_eq!(app.disk_input, "30");
        assert_eq!(app.memory_input, "8");
    }

    #[test]
    fn profile_pairs_toggle_in_management_and_edit_the_active_variant() {
        let mut temp = temp_app("profile-pair-manage");
        let app = &mut temp.app;
        {
            let registry = app.registry.as_ref().unwrap();
            restore_presets(registry);
        }
        app.refresh_profiles();
        app.profile_variants.clear();
        app.stats_mode = profiles::Variant::Recommended;
        app.step = Step::Profiles;

        let min_id = app
            .profiles
            .iter()
            .find(|profile| profile.name == "Go (min)")
            .unwrap()
            .id;
        let rec_id = app
            .profiles
            .iter()
            .find(|profile| profile.name == "Go (recommended)")
            .unwrap()
            .id;
        let rows = app.profile_rows();
        let row_index = rows
            .iter()
            .position(|row| row.language == Some("Go"))
            .unwrap()
            + 1;
        app.profile_index = row_index;

        // toggling stays on the same row
        press(app, KeyCode::Left);
        assert_eq!(app.profile_index, row_index);
        assert_eq!(
            app.profile_row_variant(&rows[row_index - 1]),
            Some(profiles::Variant::Min)
        );
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Defaults);
        assert_eq!(app.defaults_profile, Some(min_id));

        // deleting removes only the currently shown variant
        app.step = Step::Profiles;
        app.profile_index = row_index;
        press(app, KeyCode::Right);
        press(app, KeyCode::Char('d'));
        assert_eq!(app.confirm_profile_remove, Some(rec_id));
        press(app, KeyCode::Char('y'));
        assert!(!app.profiles.iter().any(|profile| profile.id == rec_id));
        assert!(app.profiles.iter().any(|profile| profile.id == min_id));

        // with one member left, left/right no longer changes it
        let rows = app.profile_rows();
        let go = rows.iter().find(|row| row.language == Some("Go")).unwrap();
        assert!(!go.has_both());
        assert_eq!(app.profile_row_variant(go), Some(profiles::Variant::Min));
        let index = rows
            .iter()
            .position(|row| row.language == Some("Go"))
            .unwrap()
            + 1;
        app.profile_index = index;
        press(app, KeyCode::Left);
        press(app, KeyCode::Right);
        assert_eq!(app.profile_row_variant(go), Some(profiles::Variant::Min));
    }

    #[test]
    fn profile_name_keys() {
        let (mut temp, _) = profile_app("profile-name-keys");
        let app = &mut temp.app;
        app.step = Step::ProfileName;
        app.profile_name_input.clear();

        press(app, KeyCode::Char('R'));
        press(app, KeyCode::Char('u'));
        assert_eq!(app.profile_name_input, "Ru");
        press(app, KeyCode::Backspace);
        assert_eq!(app.profile_name_input, "R");
        ctrl(app, 'u');
        assert_eq!(app.profile_name_input, "");

        app.profile_seed = ProfileSeed::Generic;
        press(app, KeyCode::Tab);
        assert_ne!(app.profile_seed, ProfileSeed::Generic);
        press(app, KeyCode::BackTab);

        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Profiles);
    }

    #[test]
    fn profile_conflict_keys() {
        let (mut temp, _) = profile_app("profile-conflict-keys");
        let app = &mut temp.app;
        app.step = Step::ProfileConflict;
        app.profile_conflict = Some(ProfileConflict {
            name: "Rust".into(),
            existing: 1,
            seed: ProfileSeed::Generic,
        });
        press(app, KeyCode::Esc);
        assert!(app.profile_conflict.is_none());
        assert_eq!(app.step, Step::ProfileName);

        app.step = Step::ProfileConflict;
        app.profile_conflict = Some(ProfileConflict {
            name: "Rust".into(),
            existing: 1,
            seed: ProfileSeed::Generic,
        });
        let before = app.profiles.len();
        press(app, KeyCode::Char('v'));
        assert_eq!(app.profiles.len(), before + 1);

        app.step = Step::ProfileConflict;
        app.profile_conflict = Some(ProfileConflict {
            name: "Rust".into(),
            existing: 1,
            seed: ProfileSeed::Empty,
        });
        press(app, KeyCode::Char('O'));
        assert_eq!(app.defaults_profile, Some(1));
        assert_eq!(app.step, Step::Defaults);
    }
}
