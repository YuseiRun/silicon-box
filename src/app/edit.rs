//! The Edit menu of a VM, plus the USB udev rule helper.

use super::paths::*;
use super::*;

const SUDO: &str = "sudo";

/// Which udev action the current USB selection needs, if any: install/update
/// while devices are selected, remove once the list is empty (and installed).
pub fn usb_rule_action(count: usize, link_exists: bool) -> Option<UsbRuleAction> {
    if count > 0 {
        Some(UsbRuleAction::Install)
    } else if link_exists {
        Some(UsbRuleAction::Remove)
    } else {
        None
    }
}

/// How to escalate: root needs nothing, a cached sudo timestamp needs no
/// password, otherwise the prompt asks for one.
pub fn sudo_mode(root: bool, cached: bool) -> SudoMode {
    if root {
        SudoMode::Root
    } else if cached {
        SudoMode::Cached
    } else {
        SudoMode::Password
    }
}

pub(super) fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
        .unwrap_or(false)
}

pub(super) fn sudo_cached(sudo: &str) -> bool {
    Command::new(sudo)
        .args(["-n", "true"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// argv used to run the helper: (program, args).
pub(super) fn usb_helper_command(
    sudo: &str,
    helper: &Path,
    mode: SudoMode,
) -> (String, Vec<String>) {
    let helper = helper.display().to_string();
    match mode {
        SudoMode::Root => (helper, Vec::new()),
        SudoMode::Cached => (sudo.to_string(), vec!["-n".into(), helper]),
        // -S reads the password from stdin, -p "" hides sudo's own prompt
        SudoMode::Password => (
            sudo.to_string(),
            vec!["-S".into(), "-p".into(), String::new(), helper],
        ),
    }
}

/// Run the helper, feeding the sudo password on stdin when it is needed.
pub(super) fn run_usb_helper(
    sudo: &str,
    helper: &Path,
    mode: SudoMode,
    password: &str,
) -> Result<(), String> {
    let (program, args) = usb_helper_command(sudo, helper, mode);
    let mut command = Command::new(&program);
    command.args(&args);
    if mode == SudoMode::Password {
        command.stdin(Stdio::piped());
    }
    command.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|err| format!("could not run {program}: {err}"))?;
    if mode == SudoMode::Password {
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = writeln!(stdin, "{password}");
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|err| format!("{program} failed: {err}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(sudo_failure(&String::from_utf8_lossy(&out.stderr)))
    }
}

/// Best message from sudo's stderr (wrong password, missing command, ...).
pub(super) fn sudo_failure(stderr: &str) -> String {
    let text = stderr.trim();
    let lower = text.to_ascii_lowercase();
    if lower.contains("try again") || lower.contains("incorrect password") {
        return "Wrong sudo password - try again, or Esc to skip.".to_string();
    }
    if text.is_empty() {
        "sudo failed - check the password, or run the command by hand.".to_string()
    } else {
        format!("sudo failed: {text}")
    }
}

impl UsbRulePrompt {
    /// Run the helper with this prompt's mode. Returns the success notice;
    /// the password is dropped after every attempt, successful or not.
    pub(super) fn execute(&mut self) -> Result<String, String> {
        if self.mode == SudoMode::Password && self.password.value.is_empty() {
            return Err("Enter your sudo password (Esc to skip).".into());
        }
        let result = run_usb_helper(&self.sudo, &self.helper, self.mode, &self.password.value);
        self.password.value.clear();
        self.password.cursor = 0;
        result.map(|()| match self.action {
            UsbRuleAction::Install => format!(
                "udev rule installed for {} USB device(s). Restart a running VM to use the new list.",
                self.count
            ),
            UsbRuleAction::Remove => {
                "udev rule removed - the USB devices are back to the host.".to_string()
            }
        })
    }
}

/// Notice after the USB selection changed: what to run, and that the host
/// loses the devices while the VM runs.
pub(super) fn usb_notice(dir: &Path, count: usize) -> String {
    let helper = dir.join(generate::USB_HELPER);
    if count == 0 {
        format!(
            "USB passthrough updated: 0 device(s). Run \"sudo {} --remove\" to drop the udev rule.",
            helper.display()
        )
    } else {
        format!(
            "USB passthrough updated: {count} device(s). Run \"sudo {}\" to install the udev rule that lets QEMU use them - while the VM runs, the host cannot use those USB devices.",
            helper.display()
        )
    }
}

impl App {
    pub(super) fn load_extract_command(&mut self) {
        let vm_path = self
            .found_vm
            .as_ref()
            .map(|(path, _)| path.clone())
            .unwrap_or_default();
        let global = self
            .registry
            .as_ref()
            .and_then(|registry| registry.setting("extract_cmd_global"));
        let per_vm = self
            .registry
            .as_ref()
            .and_then(|registry| registry.setting(&format!("extract_cmd:{}", vm_path.display())));
        self.extract_command = per_vm
            .or(global)
            .unwrap_or_else(|| DEFAULT_EXTRACT_COMMAND.to_string());
    }

    pub(super) fn apply_memory_edit(&mut self) {
        let out = self.work_dir();
        let usbs = self.selected_usbs();
        let memory = self.memory_gib.unwrap_or(4);
        match generate::write_run_script(
            &out,
            &self.script_name,
            self.net_mode(),
            &usbs,
            &self.vm_disk_name(),
            memory,
        ) {
            Ok(path) => {
                self.generated = Some(vec![path]);
                self.notice = Some(format!("Memory set to {memory} GiB."));
                self.error = None;
                self.step = Step::Done;
            }
            Err(err) => self.error = Some(format!("failed to update run script: {err}")),
        }
    }

    pub(super) fn apply_usb_edit(&mut self) {
        let out = self.work_dir();
        self.apply_usb_edit_in(&out);
    }

    /// Save the USB selection into the launch script and the udev rule, then
    /// ask for sudo (or finish with a notice when there is nothing to do).
    pub(super) fn apply_usb_edit_in(&mut self, out: &Path) {
        let usbs = self.selected_usbs();
        let count = usbs.len();
        let nickname = sanitize_stem(self.vm_disk_name().trim_end_matches(".qcow2"));
        let result = generate::write_run_script(
            out,
            &self.script_name,
            self.net_mode(),
            &usbs,
            &self.vm_disk_name(),
            self.memory_gib.unwrap_or(4),
        )
        .and_then(|path| {
            generate::write_usb_rules(out, &nickname, &usbs)?;
            Ok(path)
        });
        match result {
            Ok(path) => {
                self.generated = Some(vec![path]);
                self.error = None;
                self.ask_usb_rule(out, &nickname, count);
            }
            Err(err) => self.error = Some(format!("failed to update run-vm.sh: {err}")),
        }
    }

    /// Open the sudo prompt when the udev rule has to change, otherwise show
    /// the manual command and go to Done.
    pub(super) fn ask_usb_rule(&mut self, out: &Path, nickname: &str, count: usize) {
        let link = generate::usb_rule_dest(nickname);
        let Some(action) = usb_rule_action(count, link.symlink_metadata().is_ok()) else {
            self.notice = Some(usb_notice(out, count));
            self.step = Step::Done;
            return;
        };
        self.usb_prompt = Some(UsbRulePrompt {
            helper: out.join(generate::USB_HELPER),
            link,
            count,
            action,
            mode: sudo_mode(is_root(), sudo_cached(SUDO)),
            password: TextInput::new(""),
            error: None,
            sudo: SUDO.to_string(),
        });
        self.step = Step::UsbSudo;
    }

    pub(super) fn handle_usb_sudo_key(&mut self, key: KeyEvent) {
        let outcome = match self.usb_prompt.as_mut() {
            Some(prompt) => prompt.password.handle(key, false),
            None => Outcome::Cancel,
        };
        match outcome {
            Outcome::Submit => self.run_usb_prompt(),
            Outcome::Cancel => {
                let skipped = self.usb_prompt.take().map(|prompt| match prompt.action {
                    UsbRuleAction::Remove => format!(
                        "USB rule not removed. Run \"sudo {} --remove\" later.",
                        prompt.helper.display()
                    ),
                    UsbRuleAction::Install => format!(
                        "USB rule not changed. Run \"sudo {}\" later.",
                        prompt.helper.display()
                    ),
                });
                self.notice = skipped.or_else(|| Some("USB rule not changed.".into()));
                self.step = Step::Done;
            }
            Outcome::Handled => {}
        }
    }

    pub(super) fn run_usb_prompt(&mut self) {
        let outcome = match self.usb_prompt.as_mut() {
            Some(prompt) => prompt.execute(),
            None => return,
        };
        match outcome {
            Ok(notice) => {
                self.usb_prompt = None;
                self.notice = Some(notice);
                self.step = Step::Done;
            }
            Err(err) => {
                if let Some(prompt) = self.usb_prompt.as_mut() {
                    prompt.error = Some(err);
                }
            }
        }
    }

    pub(super) fn apply_ssh_edit(&mut self) {
        let setup = match self.ssh_key_setup() {
            Ok(setup) => setup,
            Err(err) => {
                self.error = Some(err);
                return;
            }
        };
        let out = self.work_dir();
        match generate::generate_edit_ssh(&self.vm_disk_name(), &setup, &self.iso_dir, &out) {
            Ok(file) => {
                self.generated = Some(vec![file]);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&out, Job::EditSsh));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write script: {err}")),
        }
    }

    pub(super) fn apply_net_edit(&mut self) {
        let out = self.work_dir();
        let net = self.net_mode();
        let usbs = self.selected_usbs();
        if let Err(err) = generate::write_run_script(
            &out,
            &self.script_name,
            net,
            &usbs,
            &self.vm_disk_name(),
            self.memory_gib.unwrap_or(4),
        ) {
            self.error = Some(format!("failed to update run script: {err}"));
            return;
        }
        match generate::generate_edit_net(&self.vm_disk_name(), net, &self.iso_dir, &out) {
            Ok(file) => {
                self.generated = Some(vec![file]);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&out, Job::EditNet));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write script: {err}")),
        }
    }

    pub(super) fn key_extract_command(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            // the ctrl shortcuts must come before the plain-char arm, which
            // would otherwise swallow them (ctrl-g is still Char('g'))
            KeyCode::Char('g') if ctrl => {
                if let Some(registry) = &self.registry {
                    let vm_path = self
                        .found_vm
                        .as_ref()
                        .map(|(path, _)| path.clone())
                        .unwrap_or_default();
                    let _ = registry.set_setting("extract_cmd_global", &self.extract_command_input);
                    let _ = registry.remove_setting(&format!("extract_cmd:{}", vm_path.display()));
                }
                self.extract_command = self.extract_command_input.clone();
                self.error = None;
                self.step = Step::EditMenu;
            }
            KeyCode::Char('d') if ctrl => {
                if let Some(registry) = &self.registry {
                    let vm_path = self
                        .found_vm
                        .as_ref()
                        .map(|(path, _)| path.clone())
                        .unwrap_or_default();
                    let _ = registry.remove_setting(&format!("extract_cmd:{}", vm_path.display()));
                }
                self.load_extract_command();
                self.error = None;
                self.step = Step::EditMenu;
            }
            KeyCode::Char(c) if !c.is_control() => self.extract_command_input.push(c),
            KeyCode::Backspace => {
                self.extract_command_input.pop();
            }
            KeyCode::Enter => {
                let vm_path = self
                    .found_vm
                    .as_ref()
                    .map(|(path, _)| path.clone())
                    .unwrap_or_default();
                if let Some(registry) = &self.registry {
                    let _ = registry.set_setting(
                        &format!("extract_cmd:{}", vm_path.display()),
                        &self.extract_command_input,
                    );
                }
                self.extract_command = self.extract_command_input.clone();
                self.error = None;
                self.step = Step::EditMenu;
            }
            KeyCode::Esc => self.step = Step::EditMenu,
            _ => {}
        }
    }
    pub(super) fn key_connect_script(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') if !self.scripts.is_empty() => {
                self.script_cursor =
                    (self.script_cursor + self.scripts.len() - 1) % self.scripts.len();
            }
            KeyCode::Down | KeyCode::Char('j') if !self.scripts.is_empty() => {
                self.script_cursor = (self.script_cursor + 1) % self.scripts.len();
            }
            KeyCode::Char('g') => self.script_cursor = 0,
            KeyCode::Char('G') => self.script_cursor = self.scripts.len().saturating_sub(1),
            KeyCode::Enter | KeyCode::Char('l') => {
                if let Some(name) = self.scripts.get(self.script_cursor).cloned() {
                    let dir = self
                        .found_vm
                        .as_ref()
                        .and_then(|(path, _)| path.parent())
                        .map(Path::to_path_buf)
                        .unwrap_or_else(cwd);
                    match generate::set_run_script(&dir, &name) {
                        Ok(()) => {
                            self.notice = Some(format!("Launch script set to '{name}'."));
                            self.error = None;
                            self.step = Step::Done;
                        }
                        Err(err) => {
                            self.error = Some(format!("failed to save the launch script: {err}"))
                        }
                    }
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditMenu,
            _ => {}
        }
    }
    /// Open the per-VM sudo command editor using `vm.conf` metadata, with a
    /// fallback to the generated installer for older VMs.
    pub(super) fn open_edit_sudo(&mut self) {
        let dir = self
            .found_vm
            .as_ref()
            .and_then(|(path, _)| path.parent())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.work_dir());
        let config = generate::read_run_config(&dir);
        self.edit_sudo_user = config
            .username
            .or_else(|| generate::detect_vm_username(&dir))
            .unwrap_or_else(|| INITIAL_USER.to_string());
        self.sudo_commands_input = match config.sudo_commands {
            Some(commands) => generate::format_sudo_commands(&commands),
            None => generate::DEFAULT_SUDO_INPUT.to_string(),
        };
        self.error = None;
        self.step = Step::EditSudo;
    }

    pub(super) fn apply_sudo_edit(&mut self) {
        let username = self.edit_sudo_user.trim().to_string();
        if !generate::valid_username(&username) {
            self.error = Some("Invalid VM username for sudo rules.".into());
            return;
        }
        let commands = match generate::sudo_commands_from_input(&self.sudo_commands_input) {
            Ok(commands) => commands,
            Err(err) => {
                self.error = Some(err);
                return;
            }
        };
        let out = self.work_dir();
        match generate::generate_edit_sudo(
            &self.vm_disk_name(),
            &username,
            &commands,
            &self.iso_dir,
            &out,
        ) {
            Ok(file) => {
                let conf_dir = self
                    .found_vm
                    .as_ref()
                    .and_then(|(path, _)| path.parent())
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| out.clone());
                if let Err(err) =
                    generate::set_vm_sudo_settings(&conf_dir, &username, &commands)
                {
                    self.error = Some(format!("failed to save vm.conf: {err}"));
                    return;
                }
                self.sudo_commands_input = generate::format_sudo_commands(&commands);
                self.generated = Some(vec![file]);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&out, Job::EditSudo));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write script: {err}")),
        }
    }

    pub(super) fn key_edit_sudo(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.sudo_commands_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.sudo_commands_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.sudo_commands_input.pop();
                self.error = None;
            }
            KeyCode::Enter => self.apply_sudo_edit(),
            KeyCode::Esc | KeyCode::Char('h') => {
                self.error = None;
                self.step = Step::EditMenu;
            }
            _ => {}
        }
    }

    pub(super) fn key_edit_nickname(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.nickname_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.nickname_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.nickname_input.pop();
                self.error = None;
            }
            KeyCode::Enter => {
                let path = self.found_vm.as_ref().map(|(path, _)| path.clone());
                if let Some(record) = self.vms.iter().find(|vm| Some(&vm.path) == path.as_ref()) {
                    let name = self.nickname_input.trim().to_string();
                    if let Some(registry) = &self.registry {
                        let _ = registry.rename_vm(record.id, &name);
                    }
                    self.refresh_vms();
                    self.notice = Some(format!("Nickname set to '{name}'."));
                    self.error = None;
                    self.step = Step::Done;
                } else {
                    self.error = Some("VM is not in the registry.".into());
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditMenu,
            _ => {}
        }
    }
    pub(super) fn key_edit_memory(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') if self.ram_confirm.is_some() => {
                self.memory_gib = self.ram_confirm.take();
                self.apply_memory_edit();
            }
            KeyCode::Char('n') | KeyCode::Char('N') if self.ram_confirm.is_some() => {
                self.ram_confirm = None;
                self.error = None;
            }
            KeyCode::Char('u') if ctrl => {
                self.memory_input.clear();
                self.ram_confirm = None;
                self.error = None;
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.memory_input.push(c);
                self.ram_confirm = None;
                self.error = None;
            }
            KeyCode::Backspace => {
                self.memory_input.pop();
                self.ram_confirm = None;
                self.error = None;
            }
            KeyCode::Enter => match self.memory_input.parse::<u64>() {
                Ok(gib) if (1..=128).contains(&gib) => {
                    if self.ram_exceeds_host(gib) {
                        self.error = Some(self.ram_too_large_message(gib));
                    } else if self.ram_above_half(gib) {
                        self.ram_confirm = Some(gib);
                        self.error = None;
                    } else {
                        self.memory_gib = Some(gib);
                        self.apply_memory_edit();
                    }
                }
                _ => self.error = Some("Enter a whole number of GiB for RAM (1-128).".into()),
            },
            KeyCode::Esc | KeyCode::Char('h') => {
                if self.ram_confirm.is_some() {
                    self.ram_confirm = None;
                } else {
                    self.step = Step::EditMenu;
                }
            }
            _ => {}
        }
    }
    pub(super) fn key_edit_menu(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.edit_index = (self.edit_index + 9) % 10;
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.edit_index = (self.edit_index + 1) % 10;
            }
            KeyCode::Enter | KeyCode::Char('l') => match self.edit_index {
                0 => {
                    self.found_vm = disk::find_vm(&self.work_dir());
                    match &self.found_vm {
                        Some((_, size)) => {
                            self.expand_input = format!("{}", size / (1 << 30) + 10);
                            self.error = None;
                            self.step = Step::ExpandSize;
                        }
                        None => self.error = Some("No .qcow2 VM found in this folder.".into()),
                    }
                }
                1 => {
                    self.usb_cursor = 0;
                    self.step = Step::EditUsb;
                }
                2 => self.step = Step::EditNet,
                3 => {
                    self.memory_input = self.memory_gib.unwrap_or(4).to_string();
                    self.ram_confirm = None;
                    self.step = Step::EditMemory;
                }
                4 => {
                    let path = self.found_vm.as_ref().map(|(path, _)| path.clone());
                    match self.vms.iter().find(|vm| Some(&vm.path) == path.as_ref()) {
                        Some(record) => {
                            self.nickname_input = record.name.clone();
                            self.step = Step::EditNickname;
                        }
                        None => {
                            self.error =
                                Some("VM is not in the registry - import it from List.".into())
                        }
                    }
                }
                5 => {
                    let dir = self
                        .found_vm
                        .as_ref()
                        .and_then(|(path, _)| path.parent())
                        .map(Path::to_path_buf)
                        .unwrap_or_else(cwd);
                    self.scripts = generate::boot_scripts(&dir);
                    self.script_cursor = 0;
                    self.step = Step::ConnectScript;
                }
                6 => {
                    self.load_extract_command();
                    self.extract_command_input = self.extract_command.clone();
                    self.step = Step::ExtractCommand;
                }
                7 => self.open_edit_ssh_key(),
                8 => self.open_edit_sudo(),
                _ => self.step = Step::Start,
            },
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
            _ => {}
        }
    }
    pub(super) fn key_edit_usb(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') if !self.usb_devices.is_empty() => {
                self.usb_cursor =
                    (self.usb_cursor + self.usb_devices.len() - 1) % self.usb_devices.len();
            }
            KeyCode::Down | KeyCode::Char('j') if !self.usb_devices.is_empty() => {
                self.usb_cursor = (self.usb_cursor + 1) % self.usb_devices.len();
            }
            KeyCode::Char('g') => self.usb_cursor = 0,
            KeyCode::Char('G') => self.usb_cursor = self.usb_devices.len().saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(selected) = self.usb_selected.get_mut(self.usb_cursor) {
                    *selected = !*selected;
                }
            }
            KeyCode::Enter | KeyCode::Char('l') => self.apply_usb_edit(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditMenu,
            _ => {}
        }
    }
    pub(super) fn key_edit_net(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.net_index = (self.net_index + NetMode::ALL.len() - 1) % NetMode::ALL.len();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.net_index = (self.net_index + 1) % NetMode::ALL.len();
            }
            KeyCode::Char('g') => self.net_index = 0,
            KeyCode::Char('G') => self.net_index = NetMode::ALL.len() - 1,
            KeyCode::Enter | KeyCode::Char('l') => self.apply_net_edit(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditMenu,
            _ => {}
        }
    }
    pub(super) fn key_expand_size(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.expand_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.expand_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.expand_input.pop();
                self.error = None;
            }
            KeyCode::Enter => {
                let target_gib = self.expand_input.parse::<u64>().ok();
                let current = self.found_vm.clone();
                match (target_gib, current) {
                    (Some(gib), Some((path, current))) if gib >= 1 => {
                        let target = gib * (1 << 30);
                        if target < current {
                            self.error = Some(
                                "The size you requested is smaller than the current size, exiting..."
                                    .into(),
                            );
                        } else if target == current {
                            self.error = Some(
                                "The size you requested is the same as the current size, exiting..."
                                    .into(),
                            );
                        } else {
                            let disk_name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string();
                            let out = self.work_dir();
                            match generate::generate_expand(&disk_name, gib, &self.iso_dir, &out) {
                                Ok(file) => {
                                    self.generated = Some(vec![file]);
                                    self.error = None;
                                    self.install = Some(InstallState::start(&out, Job::Expand));
                                    self.step = Step::Installing;
                                }
                                Err(err) => {
                                    self.error = Some(format!("failed to write script: {err}"))
                                }
                            }
                        }
                    }
                    _ => self.error = Some("Enter a whole number of GiB (e.g. 20G).".into()),
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Write an executable shell script.
    fn script(path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/bash\n{body}\n")).unwrap();
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).unwrap();
    }

    fn prompt(dir: &Path, action: UsbRuleAction, mode: SudoMode) -> UsbRulePrompt {
        UsbRulePrompt {
            helper: dir.join("helper.sh"),
            link: dir.join("rule"),
            count: 1,
            action,
            mode,
            password: TextInput::new(""),
            error: None,
            sudo: "sudo".into(),
        }
    }

    #[test]
    fn rule_action_follows_the_selection() {
        assert_eq!(usb_rule_action(0, false), None);
        assert_eq!(usb_rule_action(0, true), Some(UsbRuleAction::Remove));
        assert_eq!(usb_rule_action(2, false), Some(UsbRuleAction::Install));
        assert_eq!(usb_rule_action(2, true), Some(UsbRuleAction::Install));
    }

    #[test]
    fn sudo_mode_prefers_root_then_cache() {
        assert_eq!(sudo_mode(true, true), SudoMode::Root);
        assert_eq!(sudo_mode(true, false), SudoMode::Root);
        assert_eq!(sudo_mode(false, true), SudoMode::Cached);
        assert_eq!(sudo_mode(false, false), SudoMode::Password);
    }

    #[test]
    fn helper_command_hides_the_sudo_prompt() {
        let helper = Path::new("/tmp/helper.sh");
        assert_eq!(
            usb_helper_command("sudo", helper, SudoMode::Root),
            ("/tmp/helper.sh".into(), vec![])
        );
        assert_eq!(
            usb_helper_command("sudo", helper, SudoMode::Cached),
            ("sudo".into(), vec!["-n".into(), "/tmp/helper.sh".into()])
        );
        assert_eq!(
            usb_helper_command("sudo", helper, SudoMode::Password),
            (
                "sudo".into(),
                vec![
                    "-S".into(),
                    "-p".into(),
                    String::new(),
                    "/tmp/helper.sh".into()
                ]
            )
        );
    }

    #[test]
    fn environment_checks_run_or_fall_back() {
        // both must answer without hanging (id exists, sudo may not)
        let _ = is_root();
        assert!(!sudo_cached("/nonexistent/silicon-box/sudo"));
    }

    #[test]
    fn helper_runs_and_reports_sudo_errors() {
        let dir = std::env::temp_dir().join(format!("silicon-box-helper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let helper = dir.join("helper.sh");

        // root mode runs the helper itself
        script(&helper, "exit 0");
        assert_eq!(run_usb_helper("sudo", &helper, SudoMode::Root, ""), Ok(()));

        // a failing helper reports sudo's stderr
        script(&helper, "echo 'incorrect password' >&2; exit 1");
        let err = run_usb_helper("sudo", &helper, SudoMode::Root, "").unwrap_err();
        assert!(err.contains("Wrong sudo password"));

        // password mode feeds the password on stdin
        let fake_sudo = dir.join("fake-sudo.sh");
        script(&fake_sudo, "read -r pw; [ \"$pw\" = secret ]");
        assert_eq!(
            run_usb_helper(
                &fake_sudo.display().to_string(),
                &helper,
                SudoMode::Password,
                "secret"
            ),
            Ok(())
        );
        let err = run_usb_helper(
            &fake_sudo.display().to_string(),
            &helper,
            SudoMode::Password,
            "wrong",
        )
        .unwrap_err();
        assert!(err.contains("sudo failed"));

        // cached mode passes -n
        script(&fake_sudo, "exit 0");
        assert_eq!(
            run_usb_helper(
                &fake_sudo.display().to_string(),
                &helper,
                SudoMode::Cached,
                ""
            ),
            Ok(())
        );

        // a missing program is explained
        let err = run_usb_helper(
            "/nonexistent/silicon-box/sudo",
            &helper,
            SudoMode::Cached,
            "",
        )
        .unwrap_err();
        assert!(err.contains("could not run"));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sudo_failure_explains_wrong_passwords() {
        assert!(sudo_failure("Sorry, try again.").contains("Wrong sudo password"));
        assert!(sudo_failure("incorrect password").contains("Wrong sudo password"));
        assert!(sudo_failure("  ").contains("check the password"));
        assert!(sudo_failure("command not found").contains("command not found"));
    }

    #[test]
    fn prompt_execute_clears_the_password() {
        let dir = std::env::temp_dir().join(format!("silicon-box-prompt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // a password is required in password mode
        let mut p = prompt(&dir, UsbRuleAction::Install, SudoMode::Password);
        assert!(
            p.execute()
                .unwrap_err()
                .contains("Enter your sudo password")
        );

        // the fake sudo accepts anything; the password is cleared
        let fake_sudo = dir.join("fake-sudo.sh");
        script(&fake_sudo, "exit 0");
        let mut p = prompt(&dir, UsbRuleAction::Install, SudoMode::Password);
        p.sudo = fake_sudo.display().to_string();
        p.password = TextInput::new("secret");
        let notice = p.execute().unwrap();
        assert!(notice.contains("installed"));
        assert!(p.password.value.is_empty());
        assert_eq!(p.password.cursor, 0);

        // remove says the devices are back
        script(&dir.join("helper.sh"), "exit 0");
        let mut p = prompt(&dir, UsbRuleAction::Remove, SudoMode::Root);
        assert!(p.execute().unwrap().contains("removed"));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn usb_notice_mentions_the_helper() {
        let dir = Path::new("/vms/drobo");
        let install = usb_notice(dir, 2);
        assert!(install.contains("2 device(s)"));
        assert!(install.contains("host cannot use"));
        let removed = usb_notice(dir, 0);
        assert!(removed.contains("--remove"));
    }

    #[test]
    fn extract_command_prefers_the_vm_then_global() {
        let mut temp = temp_app("edit-extract-command");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        app.found_vm = Some((disk.clone(), 0));

        app.load_extract_command();
        assert_eq!(app.extract_command, DEFAULT_EXTRACT_COMMAND);

        app.registry
            .as_ref()
            .unwrap()
            .set_setting("extract_cmd_global", "global-cmd")
            .unwrap();
        app.load_extract_command();
        assert_eq!(app.extract_command, "global-cmd");

        app.registry
            .as_ref()
            .unwrap()
            .set_setting(&format!("extract_cmd:{}", disk.display()), "vm-cmd")
            .unwrap();
        app.load_extract_command();
        assert_eq!(app.extract_command, "vm-cmd");
    }

    #[test]
    fn memory_edit_writes_the_run_script() {
        let mut temp = temp_app("edit-memory");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        app.memory_gib = Some(6);
        app.apply_memory_edit();
        assert_eq!(app.step, Step::Done);
        assert!(app.notice.as_ref().unwrap().contains("6 GiB"));
        assert!(app.work_dir().join("run.sh").is_file());

        // a file where the folder should be fails cleanly
        let mut temp = temp_app("edit-memory-fail");
        let app = &mut temp.app;
        let file = temp.dir.join("blocker");
        std::fs::write(&file, "x").unwrap();
        app.work_dir = Some(file);
        app.apply_memory_edit();
        assert!(
            app.error
                .as_ref()
                .unwrap()
                .contains("failed to update run script")
        );
    }

    #[test]
    fn usb_edit_writes_rules_and_asks_for_sudo() {
        let mut temp = temp_app("edit-usb");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        app.found_vm = Some((temp.dir.join("vms/demo.qcow2"), 0));
        app.usb_devices = vec![UsbDevice {
            vendor: "1234".into(),
            product: "abcd".into(),
            name: "Stick".into(),
            bus: "1".into(),
            port: "1".into(),
            speed: "480".into(),
        }];
        app.usb_selected = vec![true];

        app.apply_usb_edit();
        assert!(app.work_dir().join("run.sh").is_file());
        let p = app.usb_prompt.as_ref().unwrap();
        assert_eq!(p.action, UsbRuleAction::Install);
        assert_eq!(p.count, 1);
        assert_eq!(app.step, Step::UsbSudo);

        // Esc skips the rule
        press(app, KeyCode::Esc);
        assert!(app.usb_prompt.is_none());
        assert!(app.notice.as_ref().unwrap().contains("not changed"));
        assert_eq!(app.step, Step::Done);

        // nothing selected and no link installed: just a notice
        let mut temp = temp_app("edit-usb-none");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        app.found_vm = Some((temp.dir.join("vms/demo.qcow2"), 0));
        app.usb_devices.clear();
        app.usb_selected.clear();
        app.apply_usb_edit();
        assert!(app.usb_prompt.is_none());
        assert_eq!(app.step, Step::Done);
        assert!(app.notice.as_ref().unwrap().contains("0 device(s)"));

        // failing to write is reported
        let mut temp = temp_app("edit-usb-fail");
        let app = &mut temp.app;
        let file = temp.dir.join("blocker");
        std::fs::write(&file, "x").unwrap();
        app.apply_usb_edit_in(&file);
        assert!(app.error.as_ref().unwrap().contains("failed to update"));
    }

    #[test]
    fn usb_sudo_keys_skip_or_run() {
        let mut temp = temp_app("edit-usb-sudo");
        let app = &mut temp.app;
        // no prompt: Esc still leaves the screen with a notice
        app.step = Step::UsbSudo;
        press(app, KeyCode::Esc);
        assert!(app.notice.as_ref().unwrap().contains("not changed"));
        assert_eq!(app.step, Step::Done);

        // remove action has its own message
        app.usb_prompt = Some(prompt(&temp.dir, UsbRuleAction::Remove, SudoMode::Password));
        app.step = Step::UsbSudo;
        press(app, KeyCode::Esc);
        assert!(app.notice.as_ref().unwrap().contains("not removed"));

        // Enter with an empty password sets the prompt error
        app.usb_prompt = Some(prompt(
            &temp.dir,
            UsbRuleAction::Install,
            SudoMode::Password,
        ));
        app.step = Step::UsbSudo;
        press(app, KeyCode::Enter);
        assert!(
            app.usb_prompt
                .as_ref()
                .unwrap()
                .error
                .as_ref()
                .unwrap()
                .contains("Enter your sudo password")
        );
        // typing reaches the masked field
        press(app, KeyCode::Char('p'));
        assert_eq!(app.usb_prompt.as_ref().unwrap().password.value, "p");
    }

    #[test]
    fn net_edit_writes_scripts_and_starts_the_job() {
        let mut temp = temp_app("edit-net");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        // a fake ISO keeps the spawned appliance script from downloading one
        std::fs::write(app.iso_dir.join(generate::ISO_NAME), "iso").unwrap();

        app.apply_net_edit();
        assert!(app.work_dir().join("run.sh").is_file());
        assert!(app.work_dir().join("edit-net-vm.sh").is_file());
        assert_eq!(app.step, Step::Installing);
        assert!(app.install.is_some());
        // let the spawned appliance script fail on the fake ISO before the
        // temp folder disappears
        for _ in 0..200 {
            app.poll_install();
            if app
                .install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            app.install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
        );

        // a file as work dir fails before starting anything
        let mut temp = temp_app("edit-net-fail");
        let app = &mut temp.app;
        let file = temp.dir.join("blocker");
        std::fs::write(&file, "x").unwrap();
        app.work_dir = Some(file);
        app.apply_net_edit();
        assert!(
            app.error
                .as_ref()
                .unwrap()
                .contains("failed to update run script")
        );
    }

    #[test]
    fn ssh_edit_writes_key_script_and_starts_the_job() {
        let mut temp = temp_app("edit-ssh");
        let app = &mut temp.app;
        let home = temp.dir.join("home");
        let keydir = home.join(".ssh");
        std::fs::create_dir_all(&keydir).unwrap();
        let key = keydir.join("id_ed25519");
        std::fs::write(
            &key,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();
        std::fs::write(
            keydir.join("id_ed25519.pub"),
            "ssh-ed25519 AAAA me@laptop\n",
        )
        .unwrap();
        app.ssh_home = Some(home);
        app.ssh_library = Some(temp.dir.join("library"));
        // a fake ISO keeps the spawned appliance script from downloading one
        std::fs::write(app.iso_dir.join(generate::ISO_NAME), "iso").unwrap();

        app.step = Step::EditMenu;
        app.edit_index = 7;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::SshKey);
        assert_eq!(app.ssh_key_entries.len(), 1);
        // None, Create, then the host key
        press(app, KeyCode::Down);
        press(app, KeyCode::Down);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Installing);
        let script = app.work_dir().join("edit-ssh-vm.sh");
        assert!(script.is_file());
        let text = std::fs::read_to_string(&script).unwrap();
        assert!(text.contains("BEGIN OPENSSH PRIVATE KEY"));
        assert!(text.contains("### [guest] ssh key"));
        assert!(app.install.as_ref().unwrap().job == Job::EditSsh);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
        }
        // let the spawned appliance script fail on the fake ISO before the
        // temp folder disappears
        for _ in 0..200 {
            app.poll_install();
            if app
                .install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            app.install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
        );

        // a file as work dir fails before starting anything
        let mut temp = temp_app("edit-ssh-fail");
        let app = &mut temp.app;
        app.ssh_key = SshKeyChoice::Create;
        let file = temp.dir.join("blocker");
        std::fs::write(&file, "x").unwrap();
        app.work_dir = Some(file);
        app.apply_ssh_edit();
        assert!(
            app.error
                .as_ref()
                .unwrap()
                .contains("failed to write script")
        );
    }

    #[test]
    fn sudo_edit_keys_loads_metadata_and_writes_script() {
        let mut temp = temp_app("edit-sudo");
        let app = &mut temp.app;
        let folder = temp.dir.join("vms/demo");
        let disk = folder.join("demo.qcow2");
        write_qcow2(&disk, 4);
        std::fs::create_dir_all(&folder).unwrap();
        generate::write_run_script(
            &folder,
            "run.sh",
            NetMode::InternetOnly,
            &[],
            "demo.qcow2",
            4,
        )
        .unwrap();
        generate::set_vm_sudo_settings(
            &folder,
            "alice",
            &generate::sudo_commands_from_input("poweroff").unwrap(),
        )
        .unwrap();
        app.script_name = "run.sh".into();
        app.found_vm = Some((disk, 4 << 30));
        app.step = Step::EditMenu;
        app.edit_index = 8;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditSudo);
        assert_eq!(app.edit_sudo_user, "alice");
        assert_eq!(app.sudo_commands_input, "/usr/bin/poweroff");

        // typing, backspace and clear
        press(app, KeyCode::Char('!'));
        assert_eq!(app.sudo_commands_input, "/usr/bin/poweroff!");
        press(app, KeyCode::Backspace);
        assert_eq!(app.sudo_commands_input, "/usr/bin/poweroff");
        ctrl(app, 'u');
        assert_eq!(app.sudo_commands_input, "");
        // invalid list is rejected before writing anything
        for c in "bad;cmd".chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditSudo);
        assert!(app.error.as_ref().unwrap().contains("Invalid sudo command"));
        // Back and h return to the menu
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
        app.step = Step::EditSudo;
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::EditMenu);

        // applying writes the offline script and updates vm.conf
        app.step = Step::EditSudo;
        app.sudo_commands_input = "poweroff, shutdown".into();
        // a fake ISO keeps the spawned appliance script from downloading one
        std::fs::write(app.iso_dir.join(generate::ISO_NAME), "iso").unwrap();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Installing);
        assert!(app.install.as_ref().unwrap().job == Job::EditSudo);
        let script = folder.join("edit-sudo-vm.sh");
        assert!(script.is_file());
        let text = std::fs::read_to_string(&script).unwrap();
        assert!(text.contains("alice ALL=(root) /usr/bin/poweroff, /usr/bin/shutdown"));
        assert_eq!(app.sudo_commands_input, "/usr/bin/poweroff, /usr/bin/shutdown");
        let config = generate::read_run_config(&folder);
        assert_eq!(config.username.as_deref(), Some("alice"));
        assert_eq!(
            config.sudo_commands,
            Some(generate::sudo_commands_from_input("poweroff, shutdown").unwrap())
        );
        for _ in 0..200 {
            app.poll_install();
            if app
                .install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            app.install
                .as_ref()
                .is_some_and(|state| state.result.is_some())
        );

        // an older VM without vm.conf metadata falls back to the installer
        let mut old = temp_app("edit-sudo-old");
        let old_app = &mut old.app;
        let old_folder = old.dir.join("vms/legacy");
        let old_disk = old_folder.join("legacy.qcow2");
        write_qcow2(&old_disk, 4);
        std::fs::write(
            old_folder.join("install-vm.sh"),
            "id -u bob >/dev/null 2>&1 || useradd -m -s /bin/bash bob\n",
        )
        .unwrap();
        old_app.found_vm = Some((old_disk.clone(), 4 << 30));
        old_app.step = Step::EditMenu;
        old_app.edit_index = 8;
        press(old_app, KeyCode::Enter);
        assert_eq!(old_app.step, Step::EditSudo);
        assert_eq!(old_app.edit_sudo_user, "bob");
        assert_eq!(old_app.sudo_commands_input, generate::DEFAULT_SUDO_INPUT);

        // an invalid username is rejected
        old_app.edit_sudo_user = "bad;name".into();
        press(old_app, KeyCode::Enter);
        assert!(old_app.error.as_ref().unwrap().contains("Invalid VM username"));

        // a file as work dir fails before starting anything
        let mut blocker = temp_app("edit-sudo-fail");
        let blocker_app = &mut blocker.app;
        blocker_app.edit_sudo_user = "alice".into();
        blocker_app.sudo_commands_input = "poweroff".into();
        let file = blocker.dir.join("blocker");
        std::fs::write(&file, "x").unwrap();
        blocker_app.work_dir = Some(file);
        blocker_app.apply_sudo_edit();
        assert!(
            blocker_app
                .error
                .as_ref()
                .unwrap()
                .contains("failed to write script")
        );
    }

    #[test]
    fn extract_command_keys() {
        let mut temp = temp_app("edit-extract-keys");
        let app = &mut temp.app;
        let disk = temp.dir.join("vm.qcow2");
        app.found_vm = Some((disk.clone(), 0));
        app.step = Step::ExtractCommand;
        app.extract_command_input = "cmd".into();

        press(app, KeyCode::Char('!'));
        assert_eq!(app.extract_command_input, "cmd!");
        press(app, KeyCode::Backspace);
        assert_eq!(app.extract_command_input, "cmd");

        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditMenu);
        assert_eq!(app.extract_command, "cmd");
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .setting(&format!("extract_cmd:{}", disk.display())),
            Some("cmd".into())
        );

        // ctrl-g stores it globally and drops the per-VM value
        app.step = Step::ExtractCommand;
        app.extract_command_input = "global".into();
        ctrl(app, 'g');
        assert_eq!(
            app.registry.as_ref().unwrap().setting("extract_cmd_global"),
            Some("global".into())
        );
        assert_eq!(
            app.registry
                .as_ref()
                .unwrap()
                .setting(&format!("extract_cmd:{}", disk.display())),
            None
        );

        // ctrl-d drops the per-VM value and reloads (the global one stays)
        app.step = Step::ExtractCommand;
        ctrl(app, 'd');
        assert_eq!(app.extract_command, "global");
        assert_eq!(app.step, Step::EditMenu);

        app.step = Step::ExtractCommand;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
    }

    #[test]
    fn connect_script_keys() {
        let mut temp = temp_app("edit-connect");
        let app = &mut temp.app;
        let vm = temp.dir.join("vm/vm.qcow2");
        write_qcow2(&vm, 4);
        app.found_vm = Some((vm.clone(), 4 << 30));
        app.step = Step::ConnectScript;
        app.scripts = vec!["a.sh".into(), "b.sh".into()];
        app.script_cursor = 0;

        press(app, KeyCode::Down);
        assert_eq!(app.script_cursor, 1);
        press(app, KeyCode::Up);
        assert_eq!(app.script_cursor, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.script_cursor, 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.script_cursor, 0);

        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Done);
        assert!(app.notice.as_ref().unwrap().contains("a.sh"));

        app.step = Step::ConnectScript;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
    }

    #[test]
    fn edit_nickname_keys() {
        let mut temp = temp_app("edit-nickname");
        let app = &mut temp.app;
        let disk = temp.dir.join("vms/demo.qcow2");
        write_qcow2(&disk, 4);
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.found_vm = Some((disk, 4 << 30));
        app.step = Step::EditNickname;
        app.nickname_input = "ab".into();

        press(app, KeyCode::Char('c'));
        assert_eq!(app.nickname_input, "abc");
        press(app, KeyCode::Backspace);
        assert_eq!(app.nickname_input, "ab");
        ctrl(app, 'u');
        assert_eq!(app.nickname_input, "");

        app.nickname_input = "renamed".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Done);
        assert_eq!(app.vms[0].name, "renamed");

        // a VM that is not registered cannot be renamed
        app.found_vm = Some((temp.dir.join("other.qcow2"), 0));
        app.step = Step::EditNickname;
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("not in the registry"));

        app.step = Step::EditNickname;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
    }

    #[test]
    fn edit_memory_keys() {
        let mut temp = temp_app("edit-memory-keys");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        app.system_ram_gib = Some(32);
        app.step = Step::EditMemory;
        app.memory_input = "4".into();

        press(app, KeyCode::Char('2'));
        assert_eq!(app.memory_input, "42");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        assert_eq!(app.memory_input, "");

        app.memory_input = "0".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_some());

        // above half: confirm, then apply
        app.memory_input = (app.half_ram().unwrap() + 1).to_string();
        press(app, KeyCode::Enter);
        assert!(app.ram_confirm.is_some());
        press(app, KeyCode::Char('n'));
        assert!(app.ram_confirm.is_none());
        press(app, KeyCode::Enter);
        press(app, KeyCode::Char('y'));
        assert_eq!(app.step, Step::Done);

        // more than the host: refused
        app.step = Step::EditMemory;
        app.memory_input = "32".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("new machine"));

        // a plain value applies straight away
        app.step = Step::EditMemory;
        app.memory_input = "5".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.memory_gib, Some(5));
        assert_eq!(app.step, Step::Done);

        // escape clears a pending confirmation first
        app.step = Step::EditMemory;
        app.ram_confirm = Some(9);
        press(app, KeyCode::Esc);
        assert!(app.ram_confirm.is_none());
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
    }

    #[test]
    fn edit_menu_reaches_every_entry() {
        let mut temp = temp_app("edit-menu");
        let app = &mut temp.app;
        let disk = temp.dir.join("work/vm.qcow2");
        write_qcow2(&disk, 8);
        app.work_dir = Some(disk.parent().unwrap().to_path_buf());

        app.step = Step::EditMenu;
        app.edit_index = 0;
        press(app, KeyCode::Up);
        assert_eq!(app.edit_index, 9);
        press(app, KeyCode::Down);
        assert_eq!(app.edit_index, 0);

        // expand
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ExpandSize);
        assert_eq!(app.expand_input, "18");

        // usb
        app.step = Step::EditMenu;
        app.edit_index = 1;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditUsb);

        // net
        app.step = Step::EditMenu;
        app.edit_index = 2;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditNet);

        // memory
        app.step = Step::EditMenu;
        app.edit_index = 3;
        app.memory_gib = Some(7);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditMemory);
        assert_eq!(app.memory_input, "7");

        // nickname
        app.step = Step::EditMenu;
        app.edit_index = 4;
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("import it from List"));

        // connect script
        app.step = Step::EditMenu;
        app.edit_index = 5;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ConnectScript);

        // extract command
        app.step = Step::EditMenu;
        app.edit_index = 6;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ExtractCommand);

        // SSH key
        app.step = Step::EditMenu;
        app.edit_index = 7;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::SshKey);

        // sudo commands
        app.step = Step::EditMenu;
        app.edit_index = 8;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::EditSudo);

        // back
        app.step = Step::EditMenu;
        app.edit_index = 9;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Start);

        // no disk in the folder
        app.work_dir = Some(temp.dir.join("empty"));
        std::fs::create_dir_all(temp.dir.join("empty")).unwrap();
        app.step = Step::EditMenu;
        app.edit_index = 0;
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("No .qcow2"));

        app.step = Step::EditMenu;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Start);
    }

    #[test]
    fn edit_usb_and_net_keys() {
        let mut temp = temp_app("edit-usb-net");
        let app = &mut temp.app;
        app.script_name = "run.sh".into();
        app.found_vm = Some((temp.dir.join("vms/demo.qcow2"), 0));
        app.usb_devices = vec![UsbDevice {
            vendor: "1".into(),
            product: "2".into(),
            name: "Stick".into(),
            bus: "1".into(),
            port: "1".into(),
            speed: "".into(),
        }];
        app.usb_selected = vec![false];

        app.step = Step::EditUsb;
        press(app, KeyCode::Down);
        press(app, KeyCode::Up);
        press(app, KeyCode::Char('G'));
        press(app, KeyCode::Char('g'));
        press(app, KeyCode::Char(' '));
        assert!(app.usb_selected[0]);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);

        // deselecting everything and Enter: no rule needed, notice only
        app.usb_selected[0] = false;
        app.step = Step::EditUsb;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Done);

        // net: only navigation, Enter would start the appliance
        app.step = Step::EditNet;
        let net = app.net_index;
        press(app, KeyCode::Down);
        assert_eq!(app.net_index, (net + 1) % NetMode::ALL.len());
        press(app, KeyCode::Up);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.net_index, NetMode::ALL.len() - 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.net_index, 0);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditMenu);
    }

    #[test]
    fn expand_size_keys() {
        let mut temp = temp_app("edit-expand");
        let app = &mut temp.app;
        let disk = temp.dir.join("work/vm.qcow2");
        write_qcow2(&disk, 8);
        app.work_dir = Some(disk.parent().unwrap().to_path_buf());
        app.found_vm = Some((disk.clone(), 8 << 30));
        std::fs::write(app.iso_dir.join(generate::ISO_NAME), "iso").unwrap();
        app.step = Step::ExpandSize;
        app.expand_input = "10".into();

        press(app, KeyCode::Char('5'));
        assert_eq!(app.expand_input, "105");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        assert_eq!(app.expand_input, "");

        app.expand_input = "x".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_some());

        // smaller and equal targets are refused
        app.expand_input = "4".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("smaller"));
        app.expand_input = "8".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("same"));

        // a larger target writes the script and starts the job
        app.expand_input = "12".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Installing);
        assert!(app.work_dir().join("expand-vm.sh").is_file());

        app.step = Step::ExpandSize;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Start);
    }
}
