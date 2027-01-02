//! Start, list, settings, updates and theme screens.

use super::*;

impl App {
    pub(super) fn toggle_banner(&mut self) {
        self.banner = !self.banner;
        if let Some(registry) = &self.registry {
            let _ = registry.set_setting("banner", if self.banner { "1" } else { "0" });
        }
    }

    pub(super) fn toggle_stats_mode(&mut self) {
        self.stats_mode = self.stats_mode.toggled();
        self.profile_variants.clear();
        if let Some(registry) = &self.registry {
            let _ = registry.set_setting("stats_mode", self.stats_mode.label());
        }
    }

    pub(super) fn toggle_cache_prompt(&mut self) {
        self.cache_prompt_skip = !self.cache_prompt_skip;
        if let Some(registry) = &self.registry {
            if self.cache_prompt_skip {
                let _ = registry.set_setting("cache_cleanup_skip", "1");
            } else {
                let _ = registry.remove_setting("cache_cleanup_skip");
            }
        }
    }

    pub(super) fn toggle_vim_mode(&mut self) {
        self.vim_mode = !self.vim_mode;
        if let Some(registry) = &self.registry {
            let _ = registry.set_vim_mode(self.vim_mode);
        }
    }

    pub(super) fn key_start(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.start_index = (self.start_index + 2) % 3;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.start_index = (self.start_index + 1) % 3;
            }
            KeyCode::Enter | KeyCode::Char('l') => match self.start_index {
                0 => self.start_new_vm(),
                1 => {
                    self.refresh_vms();
                    self.list_index = 0;
                    self.error = None;
                    self.step = Step::List;
                }
                _ => self.step = Step::Settings,
            },
            KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }
    pub(super) fn key_list(&mut self, key: KeyEvent) {
        let code = key.code;
        {
            let total = self.vms.len() + 2;
            match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.list_index = (self.list_index + total - 1) % total;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.list_index = (self.list_index + 1) % total;
                }
                KeyCode::Char('g') => self.list_index = 0,
                KeyCode::Char('G') => self.list_index = total - 1,
                KeyCode::Char('y') | KeyCode::Char('Y') if self.confirm_remove.is_some() => {
                    if let (Some(id), Some(registry)) = (self.confirm_remove, &self.registry) {
                        let _ = registry.remove_vm(id);
                    }
                    self.confirm_remove = None;
                    self.refresh_vms();
                }
                KeyCode::Char('n') | KeyCode::Char('N') if self.confirm_remove.is_some() => {
                    self.confirm_remove = None;
                }
                KeyCode::Char('r') | KeyCode::Char('R') if self.confirm_remove.is_some() => {
                    if let Some(id) = self.confirm_remove {
                        if let Some(record) = self.vms.iter().find(|vm| vm.id == id) {
                            self.relink_input = record.path.display().to_string();
                        }
                    }
                    self.error = None;
                    self.step = Step::RelinkPath;
                }
                KeyCode::Enter | KeyCode::Char('l') => self.open_selected_vm(),
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
                _ => {}
            }
        }
    }
    pub(super) fn key_settings(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.settings_index = (self.settings_index + SETTINGS_ITEMS - 1) % SETTINGS_ITEMS;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.settings_index = (self.settings_index + 1) % SETTINGS_ITEMS;
            }
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('l') => match self.settings_index {
                0 => {
                    self.refresh_profiles();
                    self.profile_variants.clear();
                    self.profile_index = 0;
                    self.confirm_profile_remove = None;
                    self.profile_conflict = None;
                    self.notice = None;
                    self.error = None;
                    self.step = Step::Profiles;
                }
                1 => self.toggle_stats_mode(),
                2 => self.toggle_cache_prompt(),
                3 => {
                    self.refresh_updates();
                    self.error = None;
                    self.notice = None;
                    self.step = Step::Updates;
                }
                4 => self.check_updates_manually(),
                5 => {
                    self.theme_saved = self.theme_index;
                    self.step = Step::Themes;
                }
                6 => self.toggle_vim_mode(),
                7 => self.toggle_banner(),
                _ => self.step = Step::Start,
            },
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
            _ => {}
        }
    }
    pub(super) fn key_updates(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('d') | KeyCode::Char('D') => self.start_iso_update(),
            KeyCode::Char('r') | KeyCode::Char('R') => {
                self.error = None;
                self.notice = None;
                self.refresh_updates();
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Settings,
            _ => {}
        }
    }
    pub(super) fn key_themes(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.theme_index =
                    (self.theme_index + theme::THEMES.len() - 1) % theme::THEMES.len();
                theme::set_theme(theme::THEMES[self.theme_index]);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.theme_index = (self.theme_index + 1) % theme::THEMES.len();
                theme::set_theme(theme::THEMES[self.theme_index]);
            }
            KeyCode::Char('g') => {
                self.theme_index = 0;
                theme::set_theme(theme::THEMES[self.theme_index]);
            }
            KeyCode::Char('G') => {
                self.theme_index = theme::THEMES.len() - 1;
                theme::set_theme(theme::THEMES[self.theme_index]);
            }
            KeyCode::Enter | KeyCode::Char('l') => {
                if let Some(registry) = &self.registry {
                    let _ = registry.set_setting("theme", theme::THEMES[self.theme_index].name);
                }
                self.step = Step::Settings;
            }
            KeyCode::Esc | KeyCode::Char('h') => {
                self.theme_index = self.theme_saved;
                theme::set_theme(theme::THEMES[self.theme_index]);
                self.step = Step::Settings;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn toggles_are_stored_in_the_registry() {
        let mut temp = temp_app("menus-toggles");
        let app = &mut temp.app;

        let banner = app.banner;
        app.toggle_banner();
        assert_eq!(app.banner, !banner);
        assert_eq!(
            app.registry.as_ref().unwrap().setting("banner").unwrap(),
            if app.banner { "1" } else { "0" }
        );

        let stats = app.stats_mode;
        app.toggle_stats_mode();
        assert_eq!(app.stats_mode, stats.toggled());
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("stats_mode")
                .unwrap(),
            app.stats_mode.label()
        );

        let skip = app.cache_prompt_skip;
        app.toggle_cache_prompt();
        assert_eq!(app.cache_prompt_skip, !skip);
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("cache_cleanup_skip")
                .is_some(),
            !skip
        );
        app.toggle_cache_prompt();
        assert!(
            app.registry
                .as_ref()
                .unwrap()
                .setting("cache_cleanup_skip")
                .is_none()
        );

        let vim = app.vim_mode;
        app.toggle_vim_mode();
        assert_eq!(app.vim_mode, !vim);
        assert_eq!(app.registry.as_ref().unwrap().vim_mode(), !vim);
    }

    #[test]
    fn start_menu_moves_and_opens() {
        let mut temp = bare_app("menus-start");
        let app = &mut temp.app;
        app.step = Step::Start;

        press(app, KeyCode::Up);
        assert_eq!(app.start_index, 2);
        press(app, KeyCode::Char('j'));
        assert_eq!(app.start_index, 0);
        press(app, KeyCode::Down);
        assert_eq!(app.start_index, 1);

        // the list entry
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::List);
        // nothing selected in the list: goes to the import screen
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ImportPath);

        app.step = Step::Start;
        app.start_index = 2;
        press(app, KeyCode::Char('l'));
        assert_eq!(app.step, Step::Settings);

        app.step = Step::Start;
        app.start_index = 0;
        press(app, KeyCode::Enter);
        // no profiles yet: straight into the wizard
        assert_eq!(app.step, Step::DiskSize);

        app.step = Step::Start;
        press(app, KeyCode::Esc);
        assert!(app.quit);
    }

    #[test]
    fn list_keys_navigate_and_confirm() {
        let mut temp = temp_app("menus-list");
        let app = &mut temp.app;
        let disk = temp.dir.join("vms/demo/vm.qcow2");
        write_qcow2(&disk, 4);
        let registry = app.registry.as_ref().unwrap();
        registry.add_vm("demo", &disk).unwrap();
        app.refresh_vms();
        app.step = Step::List;
        let id = app.vms[0].id;

        press(app, KeyCode::Char('j'));
        assert_eq!(app.list_index, 1);
        press(app, KeyCode::Char('j'));
        assert_eq!(app.list_index, 2);
        press(app, KeyCode::Char('j'));
        assert_eq!(app.list_index, 0, "wraps around the update entry");
        press(app, KeyCode::Up);
        assert_eq!(app.list_index, 2);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.list_index, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.list_index, 2);

        // Enter on the import entry starts in the VM folder
        app.list_index = 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ImportPath);

        // Enter on the update row asks for confirmation
        app.step = Step::List;
        app.list_index = 2;
        app.vms[0].path = disk.clone();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::UpdateRulesConfirm);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::List);

        // y / n / r answer the pending removal
        app.step = Step::List;
        app.confirm_remove = Some(id);
        press(app, KeyCode::Char('n'));
        assert!(app.confirm_remove.is_none());

        app.confirm_remove = Some(id);
        press(app, KeyCode::Char('R'));
        assert_eq!(app.step, Step::RelinkPath);
        assert_eq!(app.relink_input, disk.display().to_string());

        app.step = Step::List;
        app.confirm_remove = Some(id);
        press(app, KeyCode::Char('y'));
        assert!(app.confirm_remove.is_none());
        assert!(app.registry.as_ref().unwrap().vms().unwrap().is_empty());

        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Start);
    }

    #[test]
    fn list_enter_on_a_missing_vm_offers_relink() {
        let mut temp = temp_app("menus-list-missing");
        let app = &mut temp.app;
        let disk = temp.dir.join("vms/gone/vm.qcow2");
        let registry = app.registry.as_ref().unwrap();
        registry.add_vm("gone", &disk).unwrap();
        app.refresh_vms();
        app.step = Step::List;
        let id = app.vms[0].id;

        press(app, KeyCode::Enter);
        assert_eq!(app.confirm_remove, Some(id));
        assert_eq!(app.step, Step::List);
    }

    #[test]
    fn settings_keys_open_every_entry() {
        let mut temp = temp_app("menus-settings");
        let app = &mut temp.app;
        app.step = Step::Settings;

        press(app, KeyCode::Up);
        assert_eq!(app.settings_index, SETTINGS_ITEMS - 1);
        press(app, KeyCode::Down);
        assert_eq!(app.settings_index, 0);

        // profiles
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Profiles);

        // stats toggle
        app.step = Step::Settings;
        app.settings_index = 1;
        let stats = app.stats_mode;
        press(app, KeyCode::Char(' '));
        assert_eq!(app.stats_mode, stats.toggled());

        // cache prompt toggle
        app.settings_index = 2;
        let skip = app.cache_prompt_skip;
        press(app, KeyCode::Char('l'));
        assert_eq!(app.cache_prompt_skip, !skip);

        // themes (index 4 is the app-update check, which opens an overlay)
        app.settings_index = 5;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Themes);

        // vim mode and banner
        app.step = Step::Settings;
        app.settings_index = 6;
        let vim = app.vim_mode;
        press(app, KeyCode::Enter);
        assert_eq!(app.vim_mode, !vim);
        app.settings_index = 7;
        let banner = app.banner;
        press(app, KeyCode::Enter);
        assert_eq!(app.banner, !banner);

        // the last entry goes back
        app.settings_index = SETTINGS_ITEMS - 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Start);

        app.step = Step::Settings;
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::Start);
    }

    #[test]
    fn updates_keys_back_out_and_explain_no_iso() {
        let mut temp = bare_app("menus-updates");
        let app = &mut temp.app;
        app.step = Step::Updates;

        // no ISO date known: downloading explains why it cannot start
        app.iso_latest_date = None;
        app.iso_local_date = None;
        app.notice = None;
        press(app, KeyCode::Char('d'));
        assert!(app.notice.as_ref().unwrap().contains("press r"));

        // already up to date
        app.iso_latest_date = Some("2026.12.01".into());
        app.iso_local_date = Some("2026.12.01".into());
        press(app, KeyCode::Char('D'));
        assert!(app.notice.as_ref().unwrap().contains("up to date"));

        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Settings);
    }

    #[test]
    fn theme_keys_preview_and_save() {
        let mut temp = temp_app("menus-themes");
        let app = &mut temp.app;
        app.step = Step::Themes;
        app.theme_index = 0;
        app.theme_saved = 0;

        press(app, KeyCode::Down);
        assert_eq!(app.theme_index, 1);
        press(app, KeyCode::Up);
        assert_eq!(app.theme_index, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.theme_index, theme::THEMES.len() - 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.theme_index, 0);
        press(app, KeyCode::Down);

        // Esc reverts the preview
        press(app, KeyCode::Esc);
        assert_eq!(app.theme_index, app.theme_saved);
        assert_eq!(app.step, Step::Settings);

        // Enter saves the choice
        app.step = Step::Themes;
        press(app, KeyCode::Down);
        let chosen = theme::THEMES[app.theme_index].name;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Settings);
        assert_eq!(
            app.registry.as_ref().unwrap().setting("theme").unwrap(),
            chosen
        );
        press(app, KeyCode::Char('j'));
        // the step is not Themes any more: the key went to the settings screen
        assert_eq!(app.step, Step::Settings);
    }
}
