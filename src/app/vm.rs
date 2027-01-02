//! VM list actions: open, import, relink and delete.

use super::paths::*;
use super::*;

impl App {
    /// Boot the selected VM with its launch script.
    pub(super) fn boot_selected(&mut self) {
        let Some((path, _)) = self.found_vm.clone() else {
            self.error = Some("No VM selected.".into());
            return;
        };
        let dir = path.parent().map(Path::to_path_buf).unwrap_or_else(cwd);
        let config = generate::read_run_config(&dir);
        let Some(name) = config.script else {
            self.error =
                Some("No launch script connected - use Edit -> Connect a launch script.".into());
            return;
        };
        self.error = None;
        self.pending_run = Some(dir.join(name));
    }

    pub(super) fn refresh_vms(&mut self) {
        self.vms = self
            .registry
            .as_ref()
            .and_then(|registry| registry.vms().ok())
            .unwrap_or_default();
        let total = self.vms.len() + 2;
        if self.list_index >= total {
            self.list_index = total - 1;
        }
    }

    pub(super) fn open_selected_vm(&mut self) {
        if self.list_index < self.vms.len() {
            let record = self.vms[self.list_index].clone();
            if record.exists() {
                if let Some(dir) = record.path.parent() {
                    let _ = std::env::set_current_dir(dir);
                }
                let size = disk::qcow2_virtual_size(&record.path).unwrap_or(0);
                self.selected_vm = Some(record.id);
                self.found_vm = Some((record.path, size));
                self.menu_index = 0;
                self.error = None;
                self.notice = None;
                self.step = Step::VmMenu;
            } else {
                self.confirm_remove = Some(record.id);
            }
        } else if self.list_index == self.vms.len() {
            // start where the VM images are saved
            let _ = std::fs::create_dir_all(&self.vm_dir);
            let mut start = self.vm_dir.display().to_string();
            if !start.ends_with('/') {
                start.push('/');
            }
            self.import_input = start;
            self.error = None;
            self.step = Step::ImportPath;
            self.refresh_completions();
        } else {
            self.open_update_rules_confirm();
        }
    }

    /// The List -> "Update VM rules" entry: warn first, then harden every
    /// existing registered VM offline.
    pub(super) fn open_update_rules_confirm(&mut self) {
        self.refresh_vms();
        self.error = None;
        self.notice = None;
        if !self.vms.iter().any(|vm| vm.exists()) {
            self.error = Some("No existing VMs to update.".into());
            return;
        }
        self.step = Step::UpdateRulesConfirm;
    }

    pub(super) fn start_update_rules(&mut self) {
        self.refresh_vms();
        let mut disks = Vec::new();
        for vm in &self.vms {
            if vm.exists() && !disks.contains(&vm.path) {
                disks.push(vm.path.clone());
            }
        }
        if disks.is_empty() {
            self.error = Some("No existing VMs to update.".into());
            self.step = Step::List;
            return;
        }
        let out = self.work_dir();
        match generate::generate_update_rules(&disks, &self.iso_dir, &out) {
            Ok(file) => {
                self.generated = Some(vec![file]);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&out, Job::UpdateRules));
                self.step = Step::Installing;
            }
            Err(err) => {
                self.error = Some(format!("failed to write update rules script: {err}"));
                self.step = Step::List;
            }
        }
    }

    pub(super) fn key_update_rules_confirm(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => self.start_update_rules(),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('h') => {
                self.error = None;
                self.step = Step::List;
            }
            _ => {}
        }
    }

    /// Remove the VM opened from the list, and its files when asked to.
    pub(super) fn delete_selected_vm(&mut self) {
        let Some(id) = self.selected_vm else {
            self.error = Some("No VM selected.".into());
            self.step = Step::List;
            return;
        };
        let disk = self.found_vm.as_ref().map(|(path, _)| path.clone());
        if self.delete_files {
            if let Some(path) = &disk {
                let folder = path.parent().map(Path::to_path_buf);
                // never delete the folder we are standing in
                if let Some(folder) = &folder {
                    let here = self.work_dir();
                    if here == *folder || here.starts_with(folder) {
                        let _ = std::env::set_current_dir(&self.vm_dir);
                    }
                }
                let _ = std::fs::remove_file(path);
                if let Some(folder) = folder {
                    if folder.parent() == Some(self.vm_dir.as_path()) && folder != self.vm_dir {
                        // a per-VM folder: scripts, logs and disk go together
                        let _ = std::fs::remove_dir_all(&folder);
                    } else {
                        self.remove_vm_logs(&folder, path);
                    }
                }
            }
        }
        if let Some(registry) = &self.registry {
            if let Err(err) = registry.remove_vm(id) {
                self.error = Some(format!("failed to remove the VM: {err}"));
                return;
            }
        }
        self.selected_vm = None;
        self.confirm_remove = None;
        self.found_vm = None;
        let rule_link = disk
            .as_ref()
            .and_then(|path| path.file_stem())
            .map(|stem| generate::usb_rule_dest(&stem.to_string_lossy()));
        self.notice = Some(if self.delete_files {
            match rule_link {
                Some(link) if link.symlink_metadata().is_ok() => format!(
                    "VM and its files deleted. Its udev rule is dangling now - remove it with: sudo rm {} && sudo udevadm control --reload-rules",
                    link.display()
                ),
                _ => "VM and its files deleted.".to_string(),
            }
        } else {
            "VM removed from the list (the files stay on disk).".to_string()
        });
        self.refresh_vms();
        self.step = Step::List;
    }

    /// Delete the VM's own logs next to the disk (NICKNAME.log, NICKNAME-N.log).
    pub(super) fn remove_vm_logs(&self, folder: &Path, disk: &Path) {
        let stem = disk
            .file_stem()
            .map(|stem| stem.to_string_lossy().to_string())
            .unwrap_or_default();
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let versioned = name
                .strip_prefix(&format!("{stem}-"))
                .and_then(|rest| rest.strip_suffix(".log"))
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if name == format!("{stem}.log") || versioned {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Name of the VM opened from the list.
    pub fn selected_vm_name(&self) -> String {
        self.selected_vm
            .and_then(|id| self.vms.iter().find(|vm| vm.id == id))
            .map(|vm| vm.name.clone())
            .unwrap_or_else(|| "this VM".to_string())
    }

    pub(super) fn import_vm(&mut self) {
        let Some(path) = absolute_path(&self.import_input, &self.vm_dir) else {
            self.error = Some("Enter a path to a .qcow2 file.".into());
            return;
        };
        if !path.is_file() {
            self.error = Some(format!("File does not exist: {}", path.display()));
            return;
        }
        if disk::qcow2_virtual_size(&path).is_none() {
            self.error = Some(format!("Not a qcow2 image: {}", path.display()));
            return;
        }
        let path = path.canonicalize().unwrap_or(path);
        if let Some(registry) = &self.registry {
            let name = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
                .unwrap_or_else(|| "vm".to_string());
            if let Err(err) = registry.add_vm(&name, &path) {
                self.error = Some(format!("failed to add VM: {err}"));
                return;
            }
        }
        self.refresh_vms();
        self.error = None;
        self.step = Step::List;
    }

    pub(super) fn vm_disk_name(&self) -> String {
        self.found_vm
            .as_ref()
            .and_then(|(path, _)| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| generate::DISK.to_string())
    }

    /// Seed USB/network selections from the VM's existing launch script.
    pub(super) fn load_run_config(&mut self) {
        let config = generate::read_run_config(&self.work_dir());
        for (device, selected) in self.usb_devices.iter().zip(self.usb_selected.iter_mut()) {
            *selected = config
                .usbs
                .iter()
                .any(|(vendor, product)| *vendor == device.vendor && *product == device.product);
        }
        if let Some(net) = config.net {
            if let Some(index) = NetMode::ALL.iter().position(|mode| *mode == net) {
                self.net_index = index;
            }
        }
        if let Some(memory) = config.memory_gib {
            self.memory_gib = Some(memory);
            self.memory_input = memory.to_string();
        }
        let size = self
            .found_vm
            .as_ref()
            .map(|(_, size)| size >> 30)
            .unwrap_or(10);
        self.script_name = config.script.unwrap_or_else(|| {
            let base = generate::default_script_name(size, self.net_mode());
            generate::unique_script_name(&self.work_dir(), &base)
        });
    }

    pub(super) fn key_vm_menu(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.menu_index = (self.menu_index + 6) % 7;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.menu_index = (self.menu_index + 1) % 7;
            }
            KeyCode::Enter | KeyCode::Char('l') => match self.menu_index {
                0 => self.boot_selected(),
                1 => {
                    self.load_run_config();
                    self.edit_index = 0;
                    self.step = Step::EditMenu;
                }
                2 => {
                    self.error = None;
                    self.extract_tail.clear();
                    self.reload_extractions();
                    self.load_extract_command();
                    self.extract_index = 0;
                    self.extract_input_focus = true;
                    self.step = Step::ExtractPath;
                }
                3 => {
                    self.inject_input = self.inject_start_input();
                    self.inject_items.clear();
                    self.inject_checked_for.clear();
                    self.inject_dest = self.default_inject_dest();
                    self.error = None;
                    self.step = Step::InjectPaths;
                    self.refresh_completions();
                }
                4 => {
                    self.error = None;
                    self.start_duplicate();
                }
                5 => {
                    self.delete_index = 0;
                    self.error = None;
                    self.step = Step::DeleteVm;
                }
                _ => self.step = Step::List,
            },
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::List,
            _ => {}
        }
    }
    pub(super) fn key_delete_vm(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.delete_index = (self.delete_index + 2) % 3;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.delete_index = (self.delete_index + 1) % 3;
            }
            KeyCode::Enter | KeyCode::Char('l') => match self.delete_index {
                0 | 1 => {
                    self.delete_files = self.delete_index == 1;
                    self.step = Step::ConfirmDelete;
                }
                _ => self.step = Step::VmMenu,
            },
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::VmMenu,
            _ => {}
        }
    }
    pub(super) fn key_confirm_delete(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => self.delete_selected_vm(),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                self.step = Step::DeleteVm;
            }
            _ => {}
        }
    }
    pub(super) fn key_relink_path(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => self.relink_input.push(c),
            KeyCode::Backspace => {
                self.relink_input.pop();
            }
            KeyCode::Enter => {
                let path = absolute_path(&self.relink_input, &self.work_dir());
                match path {
                    Some(path) if path.is_file() && disk::qcow2_virtual_size(&path).is_some() => {
                        if let (Some(id), Some(registry)) = (self.confirm_remove, &self.registry) {
                            match registry.relink_vm(id, &path) {
                                Ok(()) => {
                                    self.confirm_remove = None;
                                    self.error = None;
                                    self.refresh_vms();
                                    self.step = Step::List;
                                }
                                Err(err) => {
                                    self.error = Some(format!("failed to reconnect: {err}"))
                                }
                            }
                        }
                    }
                    Some(path) => {
                        self.error = Some(format!("Not a qcow2 image: {}", path.display()))
                    }
                    None => self.error = Some("Enter a path.".into()),
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::List,
            _ => {}
        }
    }
    pub(super) fn key_import_path(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char(c) if !c.is_control() => {
                self.import_input.push(c);
                self.refresh_completions();
            }
            KeyCode::Backspace => {
                self.import_input.pop();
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
            KeyCode::Enter => self.import_vm(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::List,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    /// Write a launch script + vm.conf into the app's working folder.
    fn run_config(app: &mut App, script: &str, net: NetMode, memory: u64) {
        generate::write_run_script(&app.work_dir(), script, net, &[], "vm.qcow2", memory).unwrap();
    }

    #[test]
    fn boot_needs_a_vm_and_a_script() {
        let mut temp = temp_app("vm-boot");
        let app = &mut temp.app;
        app.boot_selected();
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));

        app.found_vm = Some((app.work_dir().join("vm.qcow2"), 4 << 30));
        app.boot_selected();
        assert!(app.error.as_ref().unwrap().contains("No launch script"));

        run_config(app, "run.sh", NetMode::InternetOnly, 4);
        app.boot_selected();
        assert!(app.error.is_none());
        assert_eq!(app.pending_run, Some(app.work_dir().join("run.sh")));
    }

    #[test]
    fn refresh_clamps_the_cursor() {
        let mut temp = temp_app("vm-refresh");
        let app = &mut temp.app;
        app.list_index = 5;
        app.refresh_vms();
        assert_eq!(app.list_index, 1, "import and update rules are left");
    }

    #[test]
    fn opening_the_list_entry_starts_an_import() {
        let mut temp = temp_app("vm-open-import");
        let app = &mut temp.app;
        app.vms.clear();
        app.list_index = 0;
        app.error = Some("old".into());
        app.open_selected_vm();
        assert_eq!(app.step, Step::ImportPath);
        assert!(app.error.is_none());
        assert!(app.import_input.ends_with('/'));
        assert_eq!(app.import_input, format!("{}/", app.vm_dir.display()));
    }

    #[test]
    fn opening_a_missing_vm_offers_relink() {
        let mut temp = temp_app("vm-open-missing");
        let app = &mut temp.app;
        let disk = temp.dir.join("vms/gone/vm.qcow2");
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("gone", &disk)
            .unwrap();
        app.refresh_vms();
        app.list_index = 0;
        app.step = Step::List;
        app.open_selected_vm();
        assert_eq!(app.confirm_remove, Some(app.vms[0].id));
        assert_eq!(app.step, Step::List, "the list stays open for the answer");
    }

    #[test]
    fn deleting_without_a_selection_reports_it() {
        let mut temp = temp_app("vm-delete-none");
        let app = &mut temp.app;
        app.selected_vm = None;
        app.step = Step::ConfirmDelete;
        app.delete_selected_vm();
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));
        assert_eq!(app.step, Step::List);
    }

    #[test]
    fn deleting_a_vm_cleans_its_logs() {
        let mut temp = temp_app("vm-delete-logs");
        let app = &mut temp.app;
        let folder = temp.dir.join("disks");
        std::fs::create_dir_all(&folder).unwrap();
        let disk = folder.join("demo.qcow2");
        write_qcow2(&disk, 4);
        for name in [
            "demo.log",
            "demo-1.log",
            "demo-2.log",
            "other.log",
            "demo-1.txt",
        ] {
            std::fs::write(folder.join(name), "x").unwrap();
        }
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.selected_vm = Some(app.vms[0].id);
        app.found_vm = Some((disk.clone(), 4 << 30));
        app.delete_files = true;
        app.delete_selected_vm();

        assert!(!disk.exists());
        assert!(!folder.join("demo.log").exists());
        assert!(!folder.join("demo-1.log").exists());
        assert!(!folder.join("demo-2.log").exists());
        assert!(folder.join("other.log").exists(), "not this VM's log");
        assert!(folder.join("demo-1.txt").exists(), "not a log");
        assert!(app.notice.as_ref().unwrap().contains("files deleted"));
        assert_eq!(app.step, Step::List);
    }

    #[test]
    fn selected_vm_name_falls_back() {
        let mut temp = temp_app("vm-name");
        let app = &mut temp.app;
        assert_eq!(app.selected_vm_name(), "this VM");
        let disk = temp.dir.join("vm.qcow2");
        write_qcow2(&disk, 4);
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.selected_vm = Some(app.vms[0].id);
        assert_eq!(app.selected_vm_name(), "demo");
        app.selected_vm = Some(999);
        assert_eq!(app.selected_vm_name(), "this VM");
    }

    #[test]
    fn import_checks_the_file() {
        let mut temp = temp_app("vm-import");
        let app = &mut temp.app;

        app.import_input = "".into();
        app.import_vm();
        assert!(app.error.as_ref().unwrap().contains("Enter a path"));

        app.import_input = "missing.qcow2".into();
        app.import_vm();
        assert!(app.error.as_ref().unwrap().contains("does not exist"));

        let text = temp.dir.join("notes.txt");
        std::fs::write(&text, "hi").unwrap();
        app.import_input = text.display().to_string();
        app.import_vm();
        assert!(app.error.as_ref().unwrap().contains("Not a qcow2"));

        let disk = temp.dir.join("good.qcow2");
        write_qcow2(&disk, 4);
        app.import_input = disk.display().to_string();
        app.import_vm();
        assert!(app.error.is_none());
        assert_eq!(app.step, Step::List);
        assert_eq!(app.vms.len(), 1);
        assert_eq!(app.vms[0].name, "good");
    }

    #[test]
    fn disk_name_follows_the_found_vm() {
        let mut temp = temp_app("vm-disk-name");
        let app = &mut temp.app;
        assert_eq!(app.vm_disk_name(), generate::DISK);
        app.found_vm = Some((PathBuf::from("/vms/demo/demo.qcow2"), 0));
        assert_eq!(app.vm_disk_name(), "demo.qcow2");
    }

    #[test]
    fn run_config_seeds_the_edit_screen() {
        let mut temp = temp_app("vm-load-config");
        let app = &mut temp.app;
        run_config(app, "custom.sh", NetMode::LanOnly, 12);
        app.usb_devices = vec![UsbDevice {
            vendor: "1".into(),
            product: "2".into(),
            name: "Stick".into(),
            bus: "1".into(),
            port: "1".into(),
            speed: "".into(),
        }];
        app.usb_selected = vec![false];
        app.found_vm = Some((temp.dir.join("vm.qcow2"), 9 << 30));

        app.load_run_config();
        assert_eq!(app.script_name, "custom.sh");
        assert_eq!(app.net_index, 2, "LanOnly");
        assert_eq!(app.memory_gib, Some(12));
        assert_eq!(app.memory_input, "12");
        assert!(!app.usb_selected[0], "no USB in the config");

        // no vm.conf: a fresh script name is suggested
        let mut temp = temp_app("vm-load-config-empty");
        let app = &mut temp.app;
        app.found_vm = Some((temp.dir.join("vm.qcow2"), 9 << 30));
        app.load_run_config();
        assert!(app.script_name.starts_with("run-"));
    }

    #[test]
    fn vm_menu_reaches_every_entry() {
        let mut temp = temp_app("vm-menu");
        let app = &mut temp.app;
        app.step = Step::VmMenu;
        app.menu_index = 0;

        press(app, KeyCode::Up);
        assert_eq!(app.menu_index, 6);
        press(app, KeyCode::Down);
        assert_eq!(app.menu_index, 0);

        // boot: no VM selected
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));

        // edit
        app.step = Step::VmMenu;
        app.menu_index = 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditMenu);

        // extract
        app.step = Step::VmMenu;
        app.menu_index = 2;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ExtractPath);

        // inject
        app.step = Step::VmMenu;
        app.menu_index = 3;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::InjectPaths);
        assert_eq!(app.inject_dest, "/home/sibox/inbox");
        assert_eq!(app.inject_input, app.inject_start_input());

        // duplicate: no VM selected
        app.step = Step::VmMenu;
        app.menu_index = 4;
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));
        assert_eq!(app.step, Step::VmMenu);

        // delete
        app.step = Step::VmMenu;
        app.menu_index = 5;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::DeleteVm);

        // back to the list
        app.step = Step::VmMenu;
        app.menu_index = 6;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::List);

        app.step = Step::VmMenu;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::List);
    }

    #[test]
    fn delete_screen_keys() {
        let mut temp = temp_app("vm-delete-keys");
        let app = &mut temp.app;
        app.step = Step::DeleteVm;
        app.delete_index = 0;

        press(app, KeyCode::Up);
        assert_eq!(app.delete_index, 2);
        press(app, KeyCode::Down);
        assert_eq!(app.delete_index, 0);

        // list only
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ConfirmDelete);
        assert!(!app.delete_files);

        // files too
        app.step = Step::DeleteVm;
        app.delete_index = 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ConfirmDelete);
        assert!(app.delete_files);

        // cancel
        press(app, KeyCode::Char('n'));
        assert_eq!(app.step, Step::DeleteVm);

        // the third entry goes back
        app.delete_index = 2;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::VmMenu);

        app.step = Step::DeleteVm;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::VmMenu);
    }

    #[test]
    fn confirm_delete_answers() {
        let mut temp = temp_app("vm-confirm-delete");
        let app = &mut temp.app;
        app.step = Step::ConfirmDelete;
        app.selected_vm = None;
        press(app, KeyCode::Char('y'));
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));
        assert_eq!(app.step, Step::List);

        app.step = Step::ConfirmDelete;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::DeleteVm);
    }

    #[test]
    fn relink_path_keys() {
        let mut temp = temp_app("vm-relink");
        let app = &mut temp.app;
        let old = temp.dir.join("old.qcow2");
        write_qcow2(&old, 4);
        let new = temp.dir.join("new.qcow2");
        write_qcow2(&new, 6);
        app.registry.as_ref().unwrap().add_vm("demo", &old).unwrap();
        app.refresh_vms();
        app.confirm_remove = Some(app.vms[0].id);
        app.step = Step::RelinkPath;
        app.relink_input.clear();

        press(app, KeyCode::Char('x'));
        assert_eq!(app.relink_input, "x");
        press(app, KeyCode::Backspace);
        assert!(app.relink_input.is_empty());

        // empty
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("Enter a path"));

        // not a qcow2
        let text = temp.dir.join("notes.txt");
        std::fs::write(&text, "hi").unwrap();
        app.relink_input = text.display().to_string();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("Not a qcow2"));

        // a real image reconnects the record
        app.relink_input = new.display().to_string();
        press(app, KeyCode::Enter);
        assert!(app.confirm_remove.is_none());
        assert_eq!(app.step, Step::List);
        assert_eq!(app.vms[0].path, new);

        app.step = Step::RelinkPath;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::List);
    }

    #[test]
    fn import_path_keys() {
        let mut temp = temp_app("vm-import-keys");
        let app = &mut temp.app;
        app.step = Step::ImportPath;
        app.import_input = format!("{}/", app.vm_dir.display());

        press(app, KeyCode::Char('x'));
        assert!(app.import_input.ends_with("/x"));
        press(app, KeyCode::Backspace);
        assert!(app.import_input.ends_with('/'));

        app.completions = vec!["one".into(), "two".into()];
        app.completion_index = 0;
        press(app, KeyCode::Up);
        assert_eq!(app.completion_index, 1);
        press(app, KeyCode::Down);
        assert_eq!(app.completion_index, 0);
        press(app, KeyCode::Tab);
        assert_eq!(app.import_input, "one");

        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::List);
    }
}
