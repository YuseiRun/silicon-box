//! Duplicating a VM: storage check, naming and copying its files.

use super::paths::sanitize_stem;
use super::*;
use std::fs;
use std::path::Path;
#[cfg(unix)]
use std::process::Command;

impl App {
    /// "Duplicate" from the VM menu: check free space first, then ask for a name.
    pub(super) fn start_duplicate(&mut self) {
        self.error = None;
        let Some((source_disk, stored_size)) = self.found_vm.clone() else {
            self.error = Some("No VM selected.".into());
            return;
        };
        if !source_disk.is_file() {
            self.error = Some(format!("VM disk not found: {}", source_disk.display()));
            return;
        }
        let size = disk::qcow2_virtual_size(&source_disk).unwrap_or(stored_size);
        let gib = (size >> 30).max(1);
        self.duplicate_gib = Some(gib);
        self.refresh_free_disk();
        match self.free_disk_gib.map(|free| disk_guard(free, gib)) {
            Some(DiskVerdict::TooLarge) => {
                self.error = Some(format!(
                    "This VM needs {gib} GiB but only {} GiB are free - you will need to move to a new machine for this configuration.",
                    self.free_disk_gib.unwrap_or_default()
                ));
            }
            Some(DiskVerdict::Tight) => {
                self.step = Step::DuplicateConfirm;
            }
            _ => self.begin_duplicate_naming(),
        }
    }

    pub(super) fn begin_duplicate_naming(&mut self) {
        let base = self
            .selected_vm
            .and_then(|id| self.vms.iter().find(|vm| vm.id == id))
            .map(|vm| vm.name.clone())
            .or_else(|| {
                self.found_vm
                    .as_ref()
                    .and_then(|(path, _)| path.file_stem())
                    .map(|stem| stem.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "vm".to_string());
        self.duplicate_name_input = self.duplicate_suggested_name(&base);
        self.error = None;
        self.step = Step::DuplicateName;
    }

    /// Suggested copy name: `NAME (1)`, `NAME (2)`, ... skipping names and
    /// folders that are already taken.
    pub(super) fn duplicate_suggested_name(&self, base: &str) -> String {
        let mut n = 1;
        loop {
            let candidate = format!("{base} ({n})");
            if !self.duplicate_name_taken(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    fn duplicate_name_taken(&self, name: &str) -> bool {
        let trimmed = name.trim();
        if self
            .vms
            .iter()
            .any(|vm| vm.name.trim().eq_ignore_ascii_case(trimmed))
        {
            return true;
        }
        let stem = sanitize_stem(trimmed);
        self.vm_dir.join(stem).exists()
    }

    pub(super) fn key_duplicate_confirm(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.error = None;
                self.begin_duplicate_naming();
            }
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc | KeyCode::Char('h') => {
                self.error = None;
                self.step = Step::VmMenu;
            }
            _ => {}
        }
    }

    pub(super) fn key_duplicate_name(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.duplicate_name_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.duplicate_name_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.duplicate_name_input.pop();
                self.error = None;
            }
            KeyCode::Enter => self.confirm_duplicate(),
            KeyCode::Esc => {
                self.error = None;
                self.step = Step::VmMenu;
            }
            _ => {}
        }
    }

    fn confirm_duplicate(&mut self) {
        let Some((source_disk, _)) = self.found_vm.clone() else {
            self.error = Some("No VM selected.".into());
            return;
        };
        let name = self.duplicate_name_input.trim().to_string();
        if name.is_empty() {
            self.error = Some("Enter a name for the new VM.".into());
            return;
        }
        if name.contains('/') {
            self.error = Some("VM name cannot contain /.".into());
            return;
        }
        self.refresh_vms();
        if self
            .vms
            .iter()
            .any(|vm| vm.name.trim().eq_ignore_ascii_case(&name))
        {
            self.error = Some(format!("A VM named '{name}' already exists."));
            return;
        }
        let stem = sanitize_stem(&name);
        let dest_dir = self.vm_dir.join(&stem);
        let dest_disk = dest_dir.join(format!("{stem}.qcow2"));
        if dest_dir.exists() || dest_disk.exists() {
            self.error = Some(format!(
                "{} already exists - choose another name.",
                dest_dir.display()
            ));
            return;
        }
        if let Err(err) = duplicate_vm_files(&source_disk, &dest_dir, &dest_disk, &stem) {
            let _ = fs::remove_dir_all(&dest_dir);
            self.error = Some(format!("failed to duplicate the VM: {err}"));
            return;
        }
        let path = dest_disk
            .canonicalize()
            .unwrap_or_else(|_| dest_disk.clone());
        if let Some(registry) = &self.registry
            && let Err(err) = registry.add_vm(&name, &path)
        {
            let _ = fs::remove_dir_all(&dest_dir);
            self.error = Some(format!("failed to add the duplicated VM: {err}"));
            return;
        }
        self.refresh_vms();
        if let Some(index) = self.vms.iter().position(|vm| vm.name == name) {
            self.list_index = index;
        }
        self.notice = Some(format!("Duplicated VM as '{name}'."));
        self.error = None;
        self.step = Step::List;
    }
}

/// Copy the disk and the VM folder's scripts/config to the new VM.
fn duplicate_vm_files(
    source_disk: &Path,
    dest_dir: &Path,
    dest_disk: &Path,
    new_stem: &str,
) -> std::io::Result<()> {
    let source_dir = source_disk
        .parent()
        .ok_or_else(|| std::io::Error::other("source disk has no folder"))?;
    let old_disk_name = source_disk
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let new_disk_name = dest_disk
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    let old_stem = source_disk
        .file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_default();

    fs::create_dir_all(dest_dir)?;
    for entry in fs::read_dir(source_dir)?.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if path == source_disk
            || file_name == old_disk_name
            || !path.is_file()
            || file_name.ends_with(".log")
        {
            continue;
        }
        fs::copy(&path, dest_dir.join(&file_name))?;
    }
    copy_disk(source_disk, dest_disk)?;

    let old_path = source_disk.display().to_string();
    let new_path = dest_disk.display().to_string();
    for entry in fs::read_dir(dest_dir)?.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if !path.is_file() || file_name.ends_with(".qcow2") {
            continue;
        }
        if file_name == generate::USB_RULES || file_name == generate::USB_HELPER {
            continue;
        }
        if !(file_name.ends_with(".sh") || file_name == "vm.conf") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let rewritten = rewrite_references(
            &text,
            &old_path,
            &new_path,
            &old_disk_name,
            &new_disk_name,
            &old_stem,
            new_stem,
        );
        if rewritten != text {
            fs::write(&path, rewritten)?;
        }
    }

    let config = generate::read_run_config(source_dir);
    let devices: Vec<UsbDevice> = config
        .usbs
        .iter()
        .map(|(vendor, product)| UsbDevice {
            vendor: vendor.clone(),
            product: product.clone(),
            name: String::new(),
            bus: String::new(),
            port: String::new(),
            speed: String::new(),
        })
        .collect();
    let usbs: Vec<&UsbDevice> = devices.iter().collect();
    if !config.usbs.is_empty()
        || source_dir.join(generate::USB_RULES).exists()
        || source_dir.join(generate::USB_HELPER).exists()
    {
        generate::write_usb_rules(dest_dir, new_stem, &usbs)?;
    }

    let generated_script = config.script.as_ref().filter(|script| {
        fs::read_to_string(source_dir.join(script))
            .map(|text| text.contains("generated by silicon-box"))
            .unwrap_or(false)
    });
    if let Some(script) = generated_script {
        let net = config.net.unwrap_or(NetMode::InternetOnly);
        let memory = config.memory_gib.unwrap_or(4);
        generate::write_run_script(dest_dir, script, net, &usbs, &new_disk_name, memory)?;
    }
    Ok(())
}

/// Rewrite copied scripts/config so they operate on the duplicate.
fn rewrite_references(
    text: &str,
    old_path: &str,
    new_path: &str,
    old_disk: &str,
    new_disk: &str,
    old_stem: &str,
    new_stem: &str,
) -> String {
    let mut text = text.replace(old_path, new_path);
    text = text.replace(old_disk, new_disk);
    text = text.replace(&format!("-name {old_stem}"), &format!("-name {new_stem}"));
    text
}

/// Copy a qcow2 while trying to keep it sparse (reflink when possible).
fn copy_disk(source: &Path, dest: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        if let Ok(status) = Command::new("cp")
            .arg("--reflink=auto")
            .arg("--sparse=always")
            .arg(source)
            .arg(dest)
            .status()
        {
            if status.success() {
                return Ok(());
            }
            let _ = fs::remove_file(dest);
        }
    }
    fs::copy(source, dest).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn source_vm(app: &mut App, dir: &Path, name: &str, net: NetMode, usbs: &[UsbDevice]) {
        let folder = app.vm_dir.join(sanitize_stem(name));
        let disk = folder.join(format!("{}.qcow2", sanitize_stem(name)));
        write_qcow2(&disk, 4);
        let script = generate::default_script_name(4, net);
        let refs: Vec<&UsbDevice> = usbs.iter().collect();
        generate::write_run_script(
            &folder,
            &script,
            net,
            &refs,
            &disk.file_name().unwrap().to_string_lossy(),
            6,
        )
        .unwrap();
        generate::set_vm_sudo_settings(
            &folder,
            "opencode",
            &generate::sudo_commands_from_input(generate::DEFAULT_SUDO_INPUT).unwrap(),
        )
        .unwrap();
        if !usbs.is_empty() {
            generate::write_usb_rules(&folder, &sanitize_stem(name), &refs).unwrap();
        }
        fs::write(folder.join("notes.txt"), "copied").unwrap();
        fs::write(folder.join("old.log"), "not copied").unwrap();
        app.registry.as_ref().unwrap().add_vm(name, &disk).unwrap();
        app.refresh_vms();
        let id = app.vms.iter().find(|vm| vm.name == name).unwrap().id;
        app.selected_vm = Some(id);
        app.found_vm = Some((disk, 4 << 30));
        let _ = dir;
    }

    #[test]
    fn suggested_names_skip_existing_vms_and_folders() {
        let mut temp = temp_app("duplicate-suggest");
        let app = &mut temp.app;
        source_vm(app, &temp.dir, "demo", NetMode::InternetOnly, &[]);
        assert_eq!(app.duplicate_suggested_name("demo"), "demo (1)");
        // an existing folder is skipped too
        fs::create_dir_all(app.vm_dir.join(sanitize_stem("demo (1)"))).unwrap();
        // a case-insensitive registry match is skipped too
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("DEMO (2)", &temp.dir.join("other.qcow2"))
            .unwrap();
        app.refresh_vms();
        assert_eq!(app.duplicate_suggested_name("demo"), "demo (3)");
    }

    #[test]
    fn storage_check_blocks_or_asks_before_naming() {
        let mut temp = temp_app("duplicate-space");
        let app = &mut temp.app;
        let folder = app.vm_dir.join("demo");
        let disk = folder.join("demo.qcow2");
        write_qcow2(&disk, 1_000_000);
        app.found_vm = Some((disk, 1_000_000 << 30));
        app.step = Step::VmMenu;
        app.start_duplicate();
        assert_eq!(app.step, Step::VmMenu);
        assert!(
            app.error
                .as_ref()
                .unwrap()
                .contains("you will need to move to a new machine")
        );

        // tight needs confirmation before asking for a name
        let free = host::free_disk_gib(&app.vm_dir).unwrap();
        let gib = free.saturating_sub(1).max(1);
        let disk = app.vm_dir.join("tight/tight.qcow2");
        write_qcow2(&disk, gib);
        app.found_vm = Some((disk, gib << 30));
        app.step = Step::VmMenu;
        app.start_duplicate();
        assert_eq!(app.step, Step::DuplicateConfirm);
        assert!(app.error.is_none());
        press(app, KeyCode::Char('n'));
        assert_eq!(app.step, Step::VmMenu);
        app.step = Step::DuplicateName;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::VmMenu);
        app.step = Step::DuplicateConfirm;
        press(app, KeyCode::Char('y'));
        assert_eq!(app.step, Step::DuplicateName);
        assert!(!app.duplicate_name_input.is_empty());
    }

    #[test]
    fn duplicates_disk_scripts_and_network_settings() {
        let mut temp = temp_app("duplicate-flow");
        let app = &mut temp.app;
        let usb = UsbDevice {
            vendor: "1234".into(),
            product: "5678".into(),
            name: "Stick".into(),
            bus: "1".into(),
            port: "1".into(),
            speed: "480".into(),
        };
        source_vm(app, &temp.dir, "demo", NetMode::LanOnly, &[usb]);
        // keep the fixture small enough for any free-space check
        let disk = app.vm_dir.join("demo/demo.qcow2");
        write_qcow2(&disk, 1);
        app.found_vm = Some((disk, 1 << 30));

        app.step = Step::VmMenu;
        app.menu_index = 4;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::DuplicateName);
        assert_eq!(app.duplicate_name_input, "demo (1)");

        // editing behaves like the new VM nickname input
        press(app, KeyCode::Char('!'));
        assert_eq!(app.duplicate_name_input, "demo (1)!");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        for c in "copy".chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter);
        assert!(app.error.is_none(), "{:?}", app.error);
        assert_eq!(app.step, Step::List);
        assert!(app.notice.as_ref().unwrap().contains("copy"));

        let source_disk = app.vm_dir.join("demo/demo.qcow2");
        let dest_dir = app.vm_dir.join("copy");
        let dest_disk = dest_dir.join("copy.qcow2");
        assert!(source_disk.is_file(), "source kept");
        assert!(dest_disk.is_file());
        assert_eq!(fs::read(&dest_disk).unwrap()[0..4], *b"QFI\xfb");
        assert_eq!(
            fs::read_to_string(dest_dir.join("notes.txt")).unwrap(),
            "copied"
        );
        assert!(!dest_dir.join("old.log").exists());

        let script = generate::default_script_name(4, NetMode::LanOnly);
        let text = fs::read_to_string(dest_dir.join(&script)).unwrap();
        assert!(text.contains("file=copy.qcow2"));
        assert!(text.contains("-name copy"));
        assert!(text.contains("-device usb-host,vendorid=0x1234,productid=0x5678"));
        let conf = fs::read_to_string(dest_dir.join("vm.conf")).unwrap();
        assert!(conf.contains("disk=copy.qcow2"));
        assert!(conf.contains("net=intranet"));
        assert!(conf.contains("mem=6"));
        assert!(conf.contains("user=opencode"));
        assert!(conf.contains("sudo=/usr/bin/poweroff, /usr/bin/shutdown"));
        let usb_rules = fs::read_to_string(dest_dir.join(generate::USB_RULES)).unwrap();
        assert!(usb_rules.contains("\"copy\""));
        let helper = fs::read_to_string(dest_dir.join(generate::USB_HELPER)).unwrap();
        assert!(helper.contains("99-silicon-box-copy.rules"));
        // the original launch script still points at the original disk
        let source_script = fs::read_to_string(app.vm_dir.join("demo").join(script)).unwrap();
        assert!(source_script.contains("file=demo.qcow2"));

        let vms = app.registry.as_ref().unwrap().vms().unwrap();
        assert_eq!(vms.len(), 2);
        assert!(
            vms.iter()
                .any(|vm| vm.name == "copy" && vm.path == dest_disk.canonicalize().unwrap())
        );
    }

    #[test]
    fn custom_launch_script_is_copied_with_new_disk() {
        let mut temp = temp_app("duplicate-custom");
        let app = &mut temp.app;
        let folder = app.vm_dir.join("demo");
        fs::create_dir_all(&folder).unwrap();
        let disk = folder.join("demo.qcow2");
        write_qcow2(&disk, 1);
        fs::write(
            folder.join("mine.sh"),
            format!(
                "#!/bin/bash\n# custom\nqemu-system-x86_64 -name demo -netdev user,id=net0 -drive file={} -nographic\n",
                disk.display()
            ),
        )
        .unwrap();
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.selected_vm = Some(app.vms[0].id);
        app.found_vm = Some((disk, 1 << 30));
        app.step = Step::VmMenu;
        app.start_duplicate();
        assert_eq!(app.step, Step::DuplicateName);
        app.duplicate_name_input = "demo (1)".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_none(), "{:?}", app.error);
        let dest = app.vm_dir.join(sanitize_stem("demo (1)"));
        let text = fs::read_to_string(dest.join("mine.sh")).unwrap();
        assert!(
            text.contains(&format!("file={}", dest.join("demo-1.qcow2").display())),
            "{text}"
        );
        assert!(text.contains("-name demo-1"), "{text}");
        assert!(text.contains("-netdev user,id=net0"), "{text}");
        assert!(
            !text.contains(
                app.vm_dir
                    .join("demo/demo.qcow2")
                    .to_string_lossy()
                    .as_ref()
            )
        );
    }

    #[test]
    fn duplicate_rejects_bad_or_taken_names() {
        let mut temp = temp_app("duplicate-names");
        let app = &mut temp.app;
        source_vm(app, &temp.dir, "demo", NetMode::InternetOnly, &[]);
        app.begin_duplicate_naming();
        app.step = Step::DuplicateName;

        app.duplicate_name_input.clear();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("Enter a name"));

        app.duplicate_name_input = "bad/name".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("cannot contain"));

        app.duplicate_name_input = "DEMO".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("already exists"));

        fs::create_dir_all(app.vm_dir.join("taken")).unwrap();
        app.duplicate_name_input = "taken".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("already exists"));

        app.step = Step::DuplicateName;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::VmMenu);

        // a missing source disk is reported
        app.found_vm = Some((temp.dir.join("gone.qcow2"), 0));
        app.start_duplicate();
        assert!(app.error.as_ref().unwrap().contains("not found"));
        app.found_vm = None;
        app.start_duplicate();
        assert!(app.error.as_ref().unwrap().contains("No VM selected"));
    }

    #[test]
    fn duplicates_into_a_new_default_name() {
        let mut temp = temp_app("duplicate-numbered");
        let app = &mut temp.app;
        source_vm(app, &temp.dir, "demo", NetMode::InternetOnly, &[]);
        let disk = app.vm_dir.join("demo/demo.qcow2");
        write_qcow2(&disk, 1);
        app.found_vm = Some((disk, 1 << 30));
        app.begin_duplicate_naming();
        assert_eq!(app.duplicate_name_input, "demo (1)");
        assert_eq!(sanitize_stem(&app.duplicate_name_input), "demo-1");
        app.confirm_duplicate();
        assert!(app.error.is_none(), "{:?}", app.error);
        assert!(app.vm_dir.join("demo-1/demo-1.qcow2").is_file());
        assert_eq!(app.vms.len(), 2);
    }
}
