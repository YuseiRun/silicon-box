//! The New VM wizard: size checks, tools, naming and confirmation.

use super::edit::usb_notice;
use super::paths::sanitize_stem;
use super::*;

impl App {
    /// Nickname of the VM being created, cleaned up for use in a file name.
    pub(super) fn vm_file_stem(&self) -> String {
        sanitize_stem(&self.vm_nickname())
    }

    /// Nickname of the VM being created (or the script name when it is empty).
    pub(super) fn vm_nickname(&self) -> String {
        if self.nickname_input.trim().is_empty() {
            self.script_name.trim_end_matches(".sh").to_string()
        } else {
            self.nickname_input.trim().to_string()
        }
    }

    /// Folder of the VM being created: the VM folder plus the nickname.
    pub fn wizard_vm_dir(&self) -> PathBuf {
        self.vm_dir.join(self.vm_file_stem())
    }

    /// Disk file for a new VM: NICKNAME.qcow2 inside the VM's folder.
    pub fn wizard_disk_name(&self) -> String {
        format!("{}.qcow2", self.vm_file_stem())
    }

    pub(super) fn wizard_disk_path(&self) -> PathBuf {
        self.wizard_vm_dir().join(self.wizard_disk_name())
    }

    /// Launch script of the VM being created, relative to the VM folder.
    pub fn wizard_launch_script(&self) -> String {
        let script = if self.script_name.is_empty() {
            "run-vm.sh".to_string()
        } else {
            self.script_name.clone()
        };
        format!("{}/{script}", self.vm_file_stem())
    }

    /// Create the VM's folder, or explain why it cannot be used.
    pub(super) fn prepare_vm_dir(&mut self) -> bool {
        let out = self.wizard_vm_dir();
        if out.exists() && !out.is_dir() {
            self.error = Some(format!(
                "{} is a file, not a folder - use the nickname '{}' or remove it.",
                out.display(),
                self.versioned_nickname()
            ));
            return false;
        }
        match std::fs::create_dir_all(&out) {
            Ok(()) => {
                self.error = None;
                true
            }
            Err(err) => {
                self.error = Some(format!("could not create {}: {err}", out.display()));
                false
            }
        }
    }

    /// Suggested nickname when the disk name is taken: NICKNAME v1, v2, ...
    pub(super) fn versioned_nickname(&self) -> String {
        let base = self.vm_nickname();
        let mut n = 1;
        loop {
            let candidate = format!("{base} v{n}");
            let stem = sanitize_stem(&candidate);
            let folder = self.vm_dir.join(&stem);
            let disk = folder.join(format!("{stem}.qcow2"));
            let blocked = disk.exists() || (folder.exists() && !folder.is_dir());
            if !blocked {
                return candidate;
            }
            n += 1;
        }
    }

    /// Delete the scripts written for this VM after the user said yes.
    pub(super) fn delete_generated_scripts(&mut self) {
        if let Some(files) = self.generated.take() {
            for file in files {
                let _ = std::fs::remove_file(file);
            }
            self.notice = Some("Scripts deleted.".into());
        }
    }

    pub(super) fn write_scripts(&self, out: &Path) -> Result<Vec<PathBuf>, String> {
        let ssh_key = self.ssh_key_setup()?;
        let sudo_commands = generate::sudo_commands_from_input(&self.sudo_commands_input)?;
        let options = generate::Options {
            disk_gib: self.disk_gib.unwrap_or(10),
            memory_gib: self.memory_gib.unwrap_or(4),
            net: self.net_mode(),
            username: self.username.value.clone(),
            password: self.password.value.clone(),
            root_password: self.root_password.value.clone(),
            autologin: self.autologin,
            gui: self.gui,
            editor: Editor::ALL[self.editor_index],
            packages: self.packages.clone(),
            script_name: self.script_name.clone(),
            tool: self
                .tools
                .get(self.tool_index)
                .map(|tool| packages::PackageCheck {
                    name: tool.package.clone(),
                    source: tool.source,
                }),
            disk_name: self.wizard_disk_name(),
            iso_dir: self.iso_dir.clone(),
            git: self.git,
            git_config: self.git_config.clone(),
            git_ssh: self.git_ssh,
            ssh_key,
            clean_cache: self.clean_cache,
            sudo_commands,
        };
        let selected = self.selected_usbs();
        generate::generate(&options, &selected, out)
            .map_err(|err| format!("failed to write scripts: {err}"))
    }

    /// Value of a default key for the running New VM wizard.
    pub(super) fn profile_value(&self, key: &str) -> Option<String> {
        self.profile_setting_for(self.wizard_profile, key)
    }

    /// Re-fill the wizard fields from the profile chosen for this VM.
    pub(super) fn apply_profile_to_wizard(&mut self) {
        let (disk, ram) = self.wizard_stats();
        self.disk_input = disk;
        self.memory_input = ram;
        self.ram_confirm = None;
        let username = self
            .profile_value("default_user")
            .unwrap_or_else(|| INITIAL_USER.to_string());
        self.username = TextInput::new(&username);
        let password = self
            .profile_value("default_password")
            .unwrap_or_else(|| INITIAL_PASSWORD.to_string());
        self.password = TextInput::new(&password);
        self.root_password = TextInput::new(&password);
        self.sudo_commands_input = generate::DEFAULT_SUDO_INPUT.to_string();
        self.packages_input = self.profile_value("default_packages").unwrap_or_default();
        self.vm_dir = self
            .profile_value("vm_dir")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(default_vm_dir);
        self.iso_dir = self
            .profile_value("iso_dir")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(generate::default_iso_dir);
        self.extract_command = self
            .profile_value("extract_cmd_global")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_EXTRACT_COMMAND.to_string());
        self.extract_dest = self
            .profile_value("default_extract_dest")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(default_extract_dest);
        self.cap_disk_to_free_space();
        self.apply_default_ssh_key();
    }

    pub(super) fn refresh_free_disk(&mut self) {
        self.free_disk_gib = host::free_disk_gib(&self.vm_dir);
    }

    /// Keep the suggested disk size under half of the free space.
    pub(super) fn cap_disk_to_free_space(&mut self) {
        let Some(available) = self.free_disk_gib else {
            return;
        };
        if let Ok(gib) = self.disk_input.parse::<u64>() {
            if disk_guard(available, gib) != DiskVerdict::Ok {
                self.disk_input = recommended_disk_gib(available).to_string();
            }
        }
    }

    /// Built-in preset behind the selected profile, when it is a language
    /// preset pair member.
    fn selected_preset(&self) -> Option<&'static profiles::Preset> {
        let (language, variant) = self
            .wizard_profile
            .and_then(|id| self.profile_name(id))
            .and_then(|name| profiles::preset_variant(&name))?;
        profiles::preset_stats(language, variant)
    }

    /// Disk and RAM the wizard starts with: the chosen profile's own values,
    /// falling back to the built-in preset stats. A recommended value is
    /// never above half the host RAM; a min above it is kept (it is the
    /// requirement) and confirmed on the RAM screen.
    pub(super) fn wizard_stats(&self) -> (String, String) {
        let preset = self.selected_preset();
        let disk = self.profile_value("default_disk").unwrap_or_else(|| {
            preset
                .map(|p| p.disk.to_string())
                .unwrap_or_else(|| INITIAL_DISK.to_string())
        });
        let mut ram = self.profile_value("default_ram").unwrap_or_else(|| {
            preset
                .map(|p| p.ram.to_string())
                .unwrap_or_else(|| INITIAL_RAM.to_string())
        });
        if preset.is_some_and(|p| p.variant == profiles::Variant::Recommended) {
            if let Some(half) = self.half_ram() {
                if self.selected_min_ram().unwrap_or(0) <= half {
                    if let Ok(gib) = ram.parse::<u64>() {
                        ram = gib.min(half).to_string();
                    }
                }
            }
        }
        (disk, ram)
    }

    /// Minimum RAM (GiB) the selected profile is designed for.
    pub fn selected_min_ram(&self) -> Option<u64> {
        if let Some((language, _)) = self
            .wizard_profile
            .and_then(|id| self.profile_name(id))
            .and_then(|name| profiles::preset_variant(&name))
        {
            return profiles::preset_stats(language, profiles::Variant::Min)
                .and_then(|preset| preset.ram.parse().ok());
        }
        self.profile_value("default_ram")
            .and_then(|value| value.parse().ok())
    }

    /// Half of this computer's RAM, when it can be detected.
    pub fn half_ram(&self) -> Option<u64> {
        self.system_ram_gib.map(host::ram_limit_gib)
    }

    /// Whether this much RAM would take more than half of the host.
    pub fn ram_above_half(&self, gib: u64) -> bool {
        self.half_ram().is_some_and(|half| gib > half)
    }

    /// Whether this much RAM would leave the host without usable memory.
    pub fn ram_exceeds_host(&self, gib: u64) -> bool {
        self.system_ram_gib.is_some_and(|total| gib >= total)
    }

    pub(super) fn ram_too_large_message(&self, gib: u64) -> String {
        format!(
            "This VM needs {gib} GiB of RAM but this computer has {} GiB - you will need to move to a new machine for this configuration.",
            self.system_ram_gib.unwrap_or_default()
        )
    }

    /// What the free space says about the current disk input.
    pub fn disk_verdict(&self) -> Option<DiskVerdict> {
        let available = self.free_disk_gib?;
        let gib = self.disk_input.parse::<u64>().ok()?;
        Some(disk_guard(available, gib))
    }

    /// Free space that would be left after the current disk input.
    pub fn disk_left_gib(&self) -> Option<u64> {
        let available = self.free_disk_gib?;
        let gib = self.disk_input.parse::<u64>().ok()?;
        Some(available.saturating_sub(gib))
    }

    /// Highest disk size recommended for the free space.
    pub fn recommended_disk(&self) -> Option<u64> {
        self.free_disk_gib.map(recommended_disk_gib)
    }

    pub(super) fn start_new_vm(&mut self) {
        self.error = None;
        self.refresh_free_disk();
        self.profile_variants.clear();
        if self.profiles.is_empty() {
            self.wizard_profile = None;
            self.apply_profile_to_wizard();
            self.start_tools_check();
            self.step = Step::DiskSize;
            return;
        }
        let rows = self.profile_rows();
        self.profile_select_index = self
            .last_profile
            .and_then(|id| {
                rows.iter()
                    .position(|row| row.contains(id))
                    .map(|index| index + 1)
            })
            .unwrap_or(0);
        self.step = Step::ProfileSelect;
    }

    pub(super) fn choose_profile(&mut self, index: usize) {
        let rows = self.profile_rows();
        self.wizard_profile = if index == 0 {
            None
        } else {
            rows.get(index - 1).and_then(|row| self.profile_row_id(row))
        };
        if let Some(registry) = &self.registry {
            match self.wizard_profile {
                Some(id) => {
                    let _ = registry.set_setting("last_profile", &id.to_string());
                }
                None => {
                    let _ = registry.remove_setting("last_profile");
                }
            }
        }
        self.last_profile = self.wizard_profile;
        self.apply_profile_to_wizard();
        // check the tool list while the rest of the wizard is filled in
        self.start_tools_check();
        self.step = Step::DiskSize;
    }

    /// Start the pacman/AUR check for the tool list once, in the background.
    pub(super) fn start_tools_check(&mut self) {
        if self.tools_checked || self.tools_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let names: Vec<String> = TOOL_CANDIDATES
                .iter()
                .map(|(_, package)| package.to_string())
                .collect();
            let checks = packages::check(&names);
            let tools: Vec<ToolOption> = TOOL_CANDIDATES
                .iter()
                .zip(checks)
                .map(|((label, _), check)| ToolOption {
                    available: matches!(
                        check.source,
                        packages::Source::Official | packages::Source::Aur
                    ),
                    label,
                    package: check.name,
                    source: check.source,
                })
                .collect();
            let _ = tx.send(tools);
        });
        self.tools_loading = true;
        self.tools_rx = Some(rx);
    }

    /// Pick up the tool check result when the background thread is done.
    pub fn poll_tools(&mut self) {
        let received = match &self.tools_rx {
            Some(rx) => match rx.try_recv() {
                Ok(tools) => Some(tools),
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => None,
            },
            None => return,
        };
        if let Some(tools) = received {
            // keep custom entries the user added while the check was running
            let custom: Vec<ToolOption> = self
                .tools
                .drain(..)
                .filter(|tool| tool.label == "Custom")
                .collect();
            self.tools = tools;
            self.tools.extend(custom);
            self.pick_default_tool();
        }
        self.tools_loading = false;
        self.tools_checked = true;
        self.tools_rx = None;
    }

    pub(super) fn pick_default_tool(&mut self) {
        let default_tool = self.profile_value("default_tool");
        self.tool_index = default_tool
            .and_then(|name| self.tools.iter().position(|tool| tool.package == name))
            .or_else(|| self.tools.iter().position(|tool| tool.label == "opencode"))
            .unwrap_or(0);
    }

    pub(super) fn enter_tool_select(&mut self) {
        self.start_tools_check();
        self.step = Step::ToolSelect;
    }

    /// Add the package typed on the ToolAdd screen to the tool list.
    pub(super) fn add_custom_tool(&mut self) {
        let name = self.tool_add_input.trim().to_string();
        if !packages::valid_name(&name) {
            self.error = Some("Invalid package name.".into());
            return;
        }
        if self.tools.iter().any(|tool| tool.package == name) {
            self.error = Some(format!("{name} is already in the list."));
            return;
        }
        self.tools.push(ToolOption {
            label: "Custom",
            package: name,
            source: packages::Source::Unknown,
            available: true,
        });
        self.tool_index = self.tools.len() - 1;
        self.tool_add_input.clear();
        self.error = None;
        self.step = Step::ToolSelect;
    }

    pub(super) fn enter_filename_step(&mut self) {
        let size = self.disk_gib.unwrap_or(10);
        let base = generate::default_script_name(size, self.net_mode());
        self.default_script = generate::unique_script_name(&self.vm_dir, &base);
        self.script_name.clear();
        self.error = None;
        self.step = Step::FileName;
    }

    pub(super) fn key_ram_size(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') if self.ram_confirm.is_some() => {
                self.memory_gib = self.ram_confirm.take();
                self.error = None;
                self.step = Step::Network;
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
                        self.error = None;
                        self.step = Step::Network;
                    }
                }
                _ => self.error = Some("Enter a whole number of GiB for RAM (1-128).".into()),
            },
            KeyCode::Esc | KeyCode::Char('h') => {
                if self.ram_confirm.is_some() {
                    self.ram_confirm = None;
                } else {
                    self.step = Step::DiskSize;
                }
            }
            _ => {}
        }
    }
    pub(super) fn key_disk_size(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') if self.storage_confirm.is_some() => {
                self.disk_gib = self.storage_confirm.take();
                self.ram_confirm = None;
                self.error = None;
                self.step = Step::RamSize;
            }
            KeyCode::Char('n') | KeyCode::Char('N') if self.storage_confirm.is_some() => {
                self.storage_confirm = None;
                self.error = None;
            }
            KeyCode::Char('u') if ctrl => {
                self.disk_input.clear();
                self.storage_confirm = None;
                self.error = None;
            }
            KeyCode::Char(c) if c.is_ascii_digit() => {
                self.disk_input.push(c);
                self.storage_confirm = None;
                self.error = None;
            }
            KeyCode::Backspace => {
                self.disk_input.pop();
                self.storage_confirm = None;
                self.error = None;
            }
            KeyCode::Enter => match self.disk_input.parse::<u64>() {
                Ok(gib) if gib >= 6 => match self.free_disk_gib.map(|free| disk_guard(free, gib)) {
                    Some(DiskVerdict::TooLarge) => {
                        self.error = Some(format!(
                            "This VM needs {gib} GiB but only {} GiB are free - you will need to move to a new machine for this configuration.",
                            self.free_disk_gib.unwrap_or_default()
                        ));
                    }
                    Some(DiskVerdict::Tight) => {
                        self.storage_confirm = Some(gib);
                        self.error = None;
                    }
                    _ => {
                        self.disk_gib = Some(gib);
                        self.ram_confirm = None;
                        self.error = None;
                        self.step = Step::RamSize;
                    }
                },
                _ => self.error = Some("Enter a whole number of GiB, at least 6 (e.g. 10).".into()),
            },
            KeyCode::Esc | KeyCode::Char('h') => {
                if self.storage_confirm.is_some() {
                    self.storage_confirm = None;
                } else {
                    self.step = if self.profiles.is_empty() {
                        Step::Start
                    } else {
                        Step::ProfileSelect
                    };
                }
            }
            _ => {}
        }
    }
    pub(super) fn key_network(&mut self, key: KeyEvent) {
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
            KeyCode::Enter | KeyCode::Char('l') => {
                self.error = None;
                self.step = Step::UsbAsk;
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::RamSize,
            _ => {}
        }
    }
    pub(super) fn key_usb_ask(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                if self.usb_devices.is_empty() {
                    self.error = Some("No USB devices detected on this host.".into());
                } else {
                    self.want_usb = true;
                    self.error = None;
                    self.step = Step::UsbSelect;
                }
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.want_usb = false;
                self.error = None;
                self.step = Step::Account;
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Network,
            _ => {}
        }
    }
    pub(super) fn key_usb_select(&mut self, key: KeyEvent) {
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
            KeyCode::Enter | KeyCode::Char('l') => self.step = Step::Account,
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::UsbAsk,
            _ => {}
        }
    }
    /// Move from the sudo command list to the git questions, starting fresh.
    pub(super) fn enter_git_ask(&mut self) {
        self.error = None;
        self.git = false;
        self.git_import_config = false;
        self.git_config_prompt = false;
        self.git_ssh = false;
        self.git_ssh_prompt = false;
        self.git_config = None;
        self.git_config_warning = None;
        self.step = Step::GitAsk;
    }

    pub(super) fn key_sudo_commands(&mut self, key: KeyEvent) {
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
            KeyCode::Enter => match generate::sudo_commands_from_input(&self.sudo_commands_input) {
                Ok(commands) => {
                    self.sudo_commands_input = generate::format_sudo_commands(&commands);
                    self.enter_git_ask();
                }
                Err(err) => self.error = Some(err),
            },
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Account,
            _ => {}
        }
    }

    pub(super) fn key_git_ask(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') if self.git_ssh_prompt => {
                self.git_ssh = true;
                self.git_ssh_prompt = false;
                self.error = None;
                self.open_wizard_ssh_key();
            }
            KeyCode::Char('n') | KeyCode::Char('N') if self.git_ssh_prompt => {
                self.git_ssh = false;
                self.git_ssh_prompt = false;
                self.ssh_key = SshKeyChoice::None;
                self.ssh_key_warning = None;
                self.error = None;
                self.step = Step::GuiAsk;
            }
            KeyCode::Char('y') | KeyCode::Char('Y') if self.git_config_prompt => {
                self.git_import_config = true;
                self.git_config = None;
                self.git_config_warning = None;
                match host::git_global_config() {
                    Some((_, config)) if !config.trim().is_empty() => {
                        self.git_config = Some(config);
                    }
                    _ => {
                        self.git_import_config = false;
                        self.git_config_warning =
                            Some("Git config wasn't sent - use Inject to add it.".into());
                    }
                }
                self.git_config_prompt = false;
                self.git_ssh_prompt = true;
                self.error = None;
            }
            KeyCode::Char('n') | KeyCode::Char('N') if self.git_config_prompt => {
                self.git_import_config = false;
                self.git_config = None;
                self.git_config_warning = None;
                self.git_config_prompt = false;
                self.git_ssh_prompt = true;
                self.error = None;
            }
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.git = true;
                self.git_config_prompt = true;
                self.git_ssh = false;
                self.git_ssh_prompt = false;
                self.error = None;
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.git = false;
                self.git_import_config = false;
                self.git_config_prompt = false;
                self.git_ssh = false;
                self.git_ssh_prompt = false;
                self.git_config = None;
                self.git_config_warning = None;
                self.git_ssh = false;
                self.ssh_key = SshKeyChoice::None;
                self.ssh_key_warning = None;
                self.error = None;
                self.step = Step::GuiAsk;
            }
            KeyCode::Esc | KeyCode::Char('h') => {
                if self.git_ssh_prompt {
                    self.git_ssh_prompt = false;
                    self.git_ssh = false;
                    self.git_config_prompt = true;
                } else if self.git_config_prompt {
                    self.git_config_prompt = false;
                } else {
                    self.step = Step::SudoCommands;
                }
            }
            _ => {}
        }
    }
    pub(super) fn key_gui_ask(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.gui = true;
                self.step = Step::EditorAsk;
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.gui = false;
                self.step = Step::EditorAsk;
            }
            KeyCode::Esc | KeyCode::Char('h') => {
                self.step = Step::GitAsk;
            }
            _ => {}
        }
    }
    pub(super) fn key_editor_ask(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.editor_index = (self.editor_index + Editor::ALL.len() - 1) % Editor::ALL.len();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.editor_index = (self.editor_index + 1) % Editor::ALL.len();
            }
            KeyCode::Char('g') => self.editor_index = 0,
            KeyCode::Char('G') => self.editor_index = Editor::ALL.len() - 1,
            KeyCode::Enter | KeyCode::Char('l') => self.enter_tool_select(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::GuiAsk,
            _ => {}
        }
    }
    pub(super) fn key_tool_select(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Up | KeyCode::Char('k') if !self.tools.is_empty() => {
                self.tool_index = (self.tool_index + self.tools.len() - 1) % self.tools.len();
            }
            KeyCode::Down | KeyCode::Char('j') if !self.tools.is_empty() => {
                self.tool_index = (self.tool_index + 1) % self.tools.len();
            }
            KeyCode::Char('g') => self.tool_index = 0,
            KeyCode::Char('G') => self.tool_index = self.tools.len().saturating_sub(1),
            KeyCode::Char('a') => {
                self.tool_add_input.clear();
                self.error = None;
                self.step = Step::ToolAdd;
            }
            KeyCode::Enter | KeyCode::Char('l') => self.step = Step::Packages,
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditorAsk,
            _ => {}
        }
    }
    pub(super) fn key_tool_add(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.tool_add_input.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.tool_add_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.tool_add_input.pop();
                self.error = None;
            }
            KeyCode::Enter => self.add_custom_tool(),
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::ToolSelect,
            _ => {}
        }
    }
    pub(super) fn key_packages(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.packages_input.clear();
                self.packages.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.packages_input.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.packages_input.pop();
                self.error = None;
            }
            KeyCode::Enter => {
                // resolved inside the VM (pacman first, then the AUR)
                self.packages = packages::parse(&self.packages_input)
                    .into_iter()
                    .map(|name| packages::PackageCheck {
                        name,
                        source: packages::Source::Unknown,
                    })
                    .collect();
                self.clean_cache = true;
                if self.cache_prompt_skip {
                    self.enter_filename_step();
                } else {
                    self.error = None;
                    self.step = Step::CacheAsk;
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => {
                self.step = Step::ToolSelect;
            }
            _ => {}
        }
    }
    pub(super) fn key_cache_ask(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Char('y') | KeyCode::Char('Y') => {
                self.clean_cache = true;
                self.error = None;
                self.enter_filename_step();
            }
            KeyCode::Char('n') | KeyCode::Char('N') => {
                self.clean_cache = false;
                self.error = None;
                self.enter_filename_step();
            }
            KeyCode::Char('d') | KeyCode::Char('D') => {
                // clean like the recommended answer and stop asking
                self.clean_cache = true;
                self.cache_prompt_skip = true;
                if let Some(registry) = &self.registry {
                    let _ = registry.set_setting("cache_cleanup_skip", "1");
                }
                self.error = None;
                self.enter_filename_step();
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Packages,
            _ => {}
        }
    }
    pub(super) fn key_file_name(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match code {
            KeyCode::Char('u') if ctrl => {
                self.script_name.clear();
                self.error = None;
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.script_name.push(c);
                self.error = None;
            }
            KeyCode::Backspace => {
                self.script_name.pop();
                self.error = None;
            }
            KeyCode::Enter => {
                let typed = self.script_name.trim().to_string();
                let name = if typed.is_empty() {
                    self.default_script.clone()
                } else {
                    typed
                };
                let name = generate::with_script_extension(&name);
                if name.contains('/') {
                    self.error = Some("File name cannot contain /.".into());
                } else {
                    self.script_name = generate::unique_script_name(&self.work_dir(), &name);
                    if self.nickname_input.trim().is_empty() {
                        self.nickname_input = self.script_name.trim_end_matches(".sh").to_string();
                    }
                    self.error = None;
                    self.step = Step::Nickname;
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Packages,
            _ => {}
        }
    }
    pub(super) fn key_nickname(&mut self, key: KeyEvent) {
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
                if self.nickname_input.trim().is_empty() {
                    // no nickname: use the (already created) script name
                    self.nickname_input = self.script_name.trim_end_matches(".sh").to_string();
                }
                self.step = Step::Confirm;
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::FileName,
            _ => {}
        }
    }
    pub(super) fn key_confirm(&mut self, key: KeyEvent) {
        let code = key.code;
        match code {
            KeyCode::Enter | KeyCode::Char('l') => {
                if !self.prepare_vm_dir() {
                    return;
                }
                let out = self.wizard_vm_dir();
                let disk = out.join(self.wizard_disk_name());
                if disk.exists() {
                    self.error = Some(format!(
                        "{} already exists - use the nickname '{}' or delete the old image.",
                        disk.display(),
                        self.versioned_nickname()
                    ));
                    return;
                }
                match self.write_scripts(&out) {
                    Ok(files) => {
                        self.generated = Some(files);
                        self.error = None;
                        if self.selected_usb_count() > 0 {
                            self.notice = Some(usb_notice(&out, self.selected_usb_count()));
                        }
                        self.install_disk_existed = disk.exists();
                        self.install_log_saved = None;
                        self.confirm_delete_scripts = false;
                        self.install = Some(InstallState::start(&out, Job::Install));
                        self.step = Step::Installing;
                    }
                    Err(err) => self.error = Some(err),
                }
            }
            KeyCode::Char('s') => {
                if !self.prepare_vm_dir() {
                    return;
                }
                let out = self.wizard_vm_dir();
                match self.write_scripts(&out) {
                    Ok(files) => {
                        self.generated = Some(files);
                        self.error = None;
                        let count = self.selected_usb_count();
                        let nickname = self.vm_file_stem();
                        self.ask_usb_rule(&out, &nickname, count);
                    }
                    Err(err) => self.error = Some(err),
                }
            }
            KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Nickname,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn wizard_app(name: &str) -> TempApp {
        let mut temp = temp_app(name);
        temp.app.free_disk_gib = None;
        temp.app.system_ram_gib = None;
        temp
    }

    fn tool(name: &str) -> ToolOption {
        ToolOption {
            label: "X",
            package: name.into(),
            source: packages::Source::Official,
            available: true,
        }
    }

    fn usb_device(vendor: &str, product: &str) -> UsbDevice {
        UsbDevice {
            vendor: vendor.into(),
            product: product.into(),
            name: "Stick".into(),
            bus: "1".into(),
            port: "1".into(),
            speed: "480".into(),
        }
    }

    #[test]
    fn vm_names_and_paths() {
        let mut temp = wizard_app("wizard-paths");
        let app = &mut temp.app;
        app.nickname_input = " My VM ".into();
        app.script_name = "run.sh".into();
        assert_eq!(app.vm_nickname(), "My VM");
        assert_eq!(app.vm_file_stem(), "My-VM");
        assert_eq!(app.wizard_disk_name(), "My-VM.qcow2");
        assert_eq!(app.wizard_vm_dir(), app.vm_dir.join("My-VM"));
        assert_eq!(app.wizard_disk_path(), app.vm_dir.join("My-VM/My-VM.qcow2"));
        assert_eq!(app.wizard_launch_script(), "My-VM/run.sh");

        app.nickname_input = "...".into();
        assert_eq!(app.vm_file_stem(), "vm");
        app.nickname_input.clear();
        app.script_name = "run-10GB-A.sh".into();
        assert_eq!(app.vm_nickname(), "run-10GB-A");
        app.script_name.clear();
        assert_eq!(app.wizard_launch_script(), "vm/run-vm.sh");
    }

    #[test]
    fn prepare_vm_dir_and_versioned_names() {
        let mut temp = wizard_app("wizard-prepare");
        let app = &mut temp.app;
        app.nickname_input = "demo".into();
        // a file where the VM folder should go
        std::fs::write(app.vm_dir.join("demo"), "x").unwrap();
        assert!(!app.prepare_vm_dir());
        assert!(app.error.as_ref().unwrap().contains("is a file"));
        std::fs::remove_file(app.vm_dir.join("demo")).unwrap();
        assert!(app.prepare_vm_dir());
        assert!(app.error.is_none());
        assert!(app.vm_dir.join("demo").is_dir());

        // versioned names skip taken disks
        assert_eq!(app.versioned_nickname(), "demo v1");
        write_qcow2(&app.vm_dir.join("demo-v1/demo-v1.qcow2"), 4);
        assert_eq!(app.versioned_nickname(), "demo v2");
    }

    #[test]
    fn generated_scripts_can_be_dropped() {
        let mut temp = wizard_app("wizard-scripts");
        let app = &mut temp.app;
        let file = temp.dir.join("run-vm.sh");
        std::fs::write(&file, "#!/bin/bash\n").unwrap();
        app.generated = Some(vec![file.clone()]);
        app.delete_generated_scripts();
        assert!(!file.exists());
        assert!(app.notice.as_ref().unwrap().contains("deleted"));
        // nothing generated: nothing happens
        app.notice = None;
        app.delete_generated_scripts();
        assert!(app.notice.is_none());
    }

    #[test]
    fn disk_and_ram_stats() {
        let mut temp = wizard_app("wizard-stats");
        let app = &mut temp.app;

        // free space unknown: the input is kept
        app.disk_input = "20".into();
        app.cap_disk_to_free_space();
        assert_eq!(app.disk_input, "20");
        assert_eq!(app.disk_verdict(), None);
        assert_eq!(app.disk_left_gib(), None);
        assert_eq!(app.recommended_disk(), None);

        app.free_disk_gib = Some(27);
        assert_eq!(app.recommended_disk(), Some(13));
        assert_eq!(app.disk_verdict(), Some(DiskVerdict::Tight));
        assert_eq!(app.disk_left_gib(), Some(7));
        app.cap_disk_to_free_space();
        assert_eq!(app.disk_input, "13");
        assert_eq!(app.disk_verdict(), Some(DiskVerdict::Ok));

        // a disk that does not fit at all is capped too
        app.disk_input = "30".into();
        assert_eq!(app.disk_verdict(), Some(DiskVerdict::TooLarge));
        assert_eq!(app.disk_left_gib(), Some(0), "27 - 30 saturates");
        app.cap_disk_to_free_space();
        assert_eq!(app.disk_input, "13");

        // an unparsable input has no verdict
        app.disk_input = "x".into();
        assert_eq!(app.disk_verdict(), None);
        assert_eq!(app.disk_left_gib(), None);
        app.disk_input = "10".into();

        // RAM checks need the host size
        app.system_ram_gib = None;
        assert_eq!(app.half_ram(), None);
        assert!(!app.ram_above_half(1000));
        assert!(!app.ram_exceeds_host(1000));
        app.system_ram_gib = Some(64);
        assert_eq!(app.half_ram(), Some(host::ram_limit_gib(64)));
        assert!(app.ram_above_half(host::ram_limit_gib(64) + 1));
        assert!(app.ram_exceeds_host(64));
        assert!(app.ram_too_large_message(64).contains("64 GiB"));

        app.refresh_free_disk();
        assert!(app.free_disk_gib.is_some());
    }

    #[test]
    fn preset_stats_use_the_selected_profile() {
        let mut temp = wizard_app("wizard-presets");
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        let min = profiles::PRESETS[0];
        let rec = profiles::PRESETS[1];
        let id = registry.add_profile(&min.name()).unwrap();
        registry
            .set_profile_setting(id, "default_disk", min.disk)
            .unwrap();
        registry
            .set_profile_setting(id, "default_ram", min.ram)
            .unwrap();
        // the recommended partner has saved values of its own
        let rec_id = registry.add_profile(&rec.name()).unwrap();
        registry
            .set_profile_setting(rec_id, "default_disk", "99")
            .unwrap();
        registry
            .set_profile_setting(rec_id, "default_ram", "9")
            .unwrap();
        app.profiles = registry.profiles().unwrap();

        app.wizard_profile = Some(id);
        app.stats_mode = profiles::Variant::Recommended;
        let (disk, ram) = app.wizard_stats();
        assert_eq!((disk.as_str(), ram.as_str()), (min.disk, min.ram));

        app.wizard_profile = Some(rec_id);
        app.stats_mode = profiles::Variant::Min;
        let (disk, ram) = app.wizard_stats();
        assert_eq!((disk.as_str(), ram.as_str()), ("99", "9"));

        // without saved values the selected variant's built-in stats are used
        registry.clear_profile_settings(rec_id).unwrap();
        let (disk, ram) = app.wizard_stats();
        assert_eq!((disk.as_str(), ram.as_str()), (rec.disk, rec.ram));

        // a recommended RAM is capped at half of the host
        app.system_ram_gib = Some(8);
        let half = app.half_ram().unwrap();
        let (_, ram) = app.wizard_stats();
        assert!(ram.parse::<u64>().unwrap() <= half);
    }

    #[test]
    fn choosing_a_profile_fills_the_extract_destination() {
        let mut temp = wizard_app("wizard-extract-dest");
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        let id = registry.add_profile("Rust").unwrap();
        registry
            .set_profile_setting(id, "default_extract_dest", "/tmp/from-profile")
            .unwrap();
        app.profiles = registry.profiles().unwrap();
        app.wizard_profile = Some(id);
        app.sudo_commands_input = "custom".into();
        app.apply_profile_to_wizard();
        assert_eq!(app.extract_dest, "/tmp/from-profile");
        assert_eq!(app.sudo_commands_input, generate::DEFAULT_SUDO_INPUT);

        // a cleared profile falls back to the home folder
        app.registry
            .as_ref()
            .unwrap()
            .clear_profile_settings(id)
            .unwrap();
        app.apply_profile_to_wizard();
        assert_eq!(app.extract_dest, default_extract_dest());
    }

    #[test]
    fn minimum_ram_comes_from_the_preset_or_the_profile() {
        let mut temp = wizard_app("wizard-min-ram");
        let app = &mut temp.app;
        let registry = app.registry.as_ref().unwrap();
        let preset = profiles::PRESETS[0];
        let id = registry.add_profile(&preset.name()).unwrap();
        app.profiles = registry.profiles().unwrap();
        app.wizard_profile = Some(id);
        assert_eq!(app.selected_min_ram(), preset.ram.parse().ok());

        // a custom profile uses its stored value
        let custom = registry.add_profile("Mine").unwrap();
        registry
            .set_profile_setting(custom, "default_ram", "6")
            .unwrap();
        app.profiles = registry.profiles().unwrap();
        app.wizard_profile = Some(custom);
        assert_eq!(app.selected_min_ram(), Some(6));

        // no value at all
        app.wizard_profile = None;
        assert_eq!(app.selected_min_ram(), None);
    }

    #[test]
    fn new_vm_starts_from_the_last_profile() {
        let mut temp = wizard_app("wizard-start");
        let app = &mut temp.app;
        app.profiles.clear();
        app.start_new_vm();
        assert_eq!(app.step, Step::DiskSize);
        assert!(app.tools_loading || app.tools_checked);

        let registry = app.registry.as_ref().unwrap();
        let id = registry.add_profile("Rust").unwrap();
        app.profiles = registry.profiles().unwrap();
        app.last_profile = Some(id);
        app.start_new_vm();
        assert_eq!(app.step, Step::ProfileSelect);
        assert_eq!(app.profile_select_index, 1);

        // a stale last profile falls back to the first entry
        app.last_profile = Some(999);
        app.start_new_vm();
        assert_eq!(app.profile_select_index, 0);
    }

    #[test]
    fn tool_check_results_are_picked_up() {
        let mut temp = wizard_app("wizard-tools");
        let app = &mut temp.app;
        // no check running
        app.poll_tools();

        let (tx, rx) = mpsc::channel();
        app.tools_rx = Some(rx);
        app.tools_loading = true;
        app.tools = vec![ToolOption {
            label: "Custom",
            package: "mine".into(),
            source: packages::Source::Unknown,
            available: true,
        }];
        // nothing sent yet
        app.poll_tools();
        assert!(app.tools_loading);
        tx.send(vec![tool("opencode")]).unwrap();
        app.poll_tools();
        assert!(!app.tools_loading);
        assert!(app.tools_checked);
        assert_eq!(app.tools.len(), 2);
        assert_eq!(app.tools[1].label, "Custom");
        assert_eq!(app.tool_index, 0, "opencode is preferred");

        // a dropped sender finishes the check too
        let (tx, rx) = mpsc::channel::<Vec<ToolOption>>();
        app.tools_rx = Some(rx);
        app.tools_loading = true;
        app.tools_checked = false;
        drop(tx);
        app.poll_tools();
        assert!(!app.tools_loading);
        assert!(app.tools_checked);
        assert!(app.tools_rx.is_none());
    }

    #[test]
    fn default_tool_prefers_the_profile_setting() {
        let mut temp = wizard_app("wizard-default-tool");
        let app = &mut temp.app;
        app.tools = vec![tool("opencode"), tool("other")];
        app.registry
            .as_ref()
            .unwrap()
            .set_setting("default_tool", "other")
            .unwrap();
        app.wizard_profile = None;
        app.pick_default_tool();
        assert_eq!(app.tool_index, 1);

        app.registry
            .as_ref()
            .unwrap()
            .remove_setting("default_tool")
            .unwrap();
        app.pick_default_tool();
        assert_eq!(app.tool_index, 0);

        app.tools.clear();
        app.pick_default_tool();
        assert_eq!(app.tool_index, 0);
    }

    #[test]
    fn disk_size_keys() {
        let mut temp = wizard_app("wizard-disk-keys");
        let app = &mut temp.app;
        app.step = Step::DiskSize;
        app.disk_input = "10".into();

        press(app, KeyCode::Char('5'));
        assert_eq!(app.disk_input, "105");
        press(app, KeyCode::Backspace);
        assert_eq!(app.disk_input, "10");
        ctrl(app, 'u');
        assert_eq!(app.disk_input, "");

        // too small
        app.disk_input = "5".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_some());

        // fits
        app.disk_input = "10".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.disk_gib, Some(10));
        assert_eq!(app.step, Step::RamSize);

        // tight: asks first
        app.step = Step::DiskSize;
        app.free_disk_gib = Some(27);
        app.disk_input = "20".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.storage_confirm, Some(20));
        press(app, KeyCode::Char('n'));
        assert!(app.storage_confirm.is_none());
        press(app, KeyCode::Enter);
        press(app, KeyCode::Char('y'));
        assert_eq!(app.disk_gib, Some(20));
        assert_eq!(app.step, Step::RamSize);

        // too large
        app.step = Step::DiskSize;
        app.disk_input = "100".into();
        press(app, KeyCode::Enter);
        assert!(
            app.error
                .as_ref()
                .unwrap()
                .contains("move to a new machine")
        );

        // escape clears the confirmation first, then goes back
        app.storage_confirm = Some(20);
        press(app, KeyCode::Esc);
        assert!(app.storage_confirm.is_none());
        app.profiles.clear();
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Start);
        app.step = Step::DiskSize;
        app.profiles = vec![registry::ProfileRecord {
            id: 1,
            name: "Rust".into(),
        }];
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::ProfileSelect);
    }

    #[test]
    fn ram_size_keys() {
        let mut temp = wizard_app("wizard-ram-keys");
        let app = &mut temp.app;
        app.step = Step::RamSize;
        app.memory_input = "4".into();
        app.system_ram_gib = Some(32);

        press(app, KeyCode::Char('2'));
        assert_eq!(app.memory_input, "42");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        assert_eq!(app.memory_input, "");

        // invalid
        app.memory_input = "0".into();
        press(app, KeyCode::Enter);
        assert!(app.error.is_some());

        app.memory_input = "4".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.memory_gib, Some(4));
        assert_eq!(app.step, Step::Network);

        // above half the host: needs a confirmation
        app.step = Step::RamSize;
        let above = app.half_ram().unwrap() + 1;
        app.memory_input = above.to_string();
        press(app, KeyCode::Enter);
        assert_eq!(app.ram_confirm, Some(above));
        press(app, KeyCode::Char('n'));
        assert!(app.ram_confirm.is_none());
        press(app, KeyCode::Enter);
        press(app, KeyCode::Char('y'));
        assert_eq!(app.memory_gib, Some(above));
        assert_eq!(app.step, Step::Network);

        // more than the whole host: refused
        app.step = Step::RamSize;
        app.memory_input = "32".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("new machine"));

        // escape
        app.ram_confirm = Some(above);
        press(app, KeyCode::Esc);
        assert!(app.ram_confirm.is_none());
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::DiskSize);
    }

    #[test]
    fn network_and_usb_keys() {
        let mut temp = wizard_app("wizard-net-usb");
        let app = &mut temp.app;
        app.step = Step::Network;
        let start = app.net_index;
        press(app, KeyCode::Down);
        assert_eq!(app.net_index, (start + 1) % NetMode::ALL.len());
        press(app, KeyCode::Up);
        assert_eq!(app.net_index, start);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.net_index, NetMode::ALL.len() - 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.net_index, 0);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::UsbAsk);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Network);

        // no USB devices: cannot select any
        app.step = Step::UsbAsk;
        app.usb_devices.clear();
        press(app, KeyCode::Char('y'));
        assert!(app.error.as_ref().unwrap().contains("No USB"));
        press(app, KeyCode::Char('n'));
        assert_eq!(app.step, Step::Account);

        // with devices
        app.step = Step::UsbAsk;
        app.usb_devices = vec![usb_device("1111", "2222")];
        app.usb_selected = vec![false];
        press(app, KeyCode::Char('Y'));
        assert_eq!(app.step, Step::UsbSelect);
        assert!(app.want_usb);
        press(app, KeyCode::Down);
        press(app, KeyCode::Up);
        press(app, KeyCode::Char('G'));
        press(app, KeyCode::Char('g'));
        press(app, KeyCode::Char(' '));
        assert!(app.usb_selected[0]);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Account);
        app.step = Step::UsbSelect;
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::UsbAsk);
    }

    #[test]
    fn sudo_commands_step_validates_and_continues() {
        let mut temp = wizard_app("wizard-sudo");
        let app = &mut temp.app;
        app.username = crate::input::TextInput::new("alice");
        app.step = Step::SudoCommands;
        app.sudo_commands_input = "poweroff".into();

        press(app, KeyCode::Char('x'));
        assert_eq!(app.sudo_commands_input, "poweroffx");
        press(app, KeyCode::Backspace);
        assert_eq!(app.sudo_commands_input, "poweroff");
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::GitAsk);
        assert_eq!(app.sudo_commands_input, "/usr/bin/poweroff");

        // invalid commands stay on the step with an error
        app.step = Step::SudoCommands;
        ctrl(app, 'u');
        assert_eq!(app.sudo_commands_input, "");
        for c in "poweroff; reboot".chars() {
            press(app, KeyCode::Char(c));
        }
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::SudoCommands);
        assert!(app.error.is_some());

        // Back and h return to Account, then Esc on Account returns to USB
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Account);
        app.step = Step::SudoCommands;
        press(app, KeyCode::Char('h'));
        assert_eq!(app.step, Step::Account);

        // custom list reaches the generated installer and vm.conf
        app.step = Step::SudoCommands;
        app.sudo_commands_input = "poweroff, /usr/bin/systemctl restart foo".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::GitAsk);
        app.username = crate::input::TextInput::new("alice");
        app.password = crate::input::TextInput::new("pw");
        app.root_password = crate::input::TextInput::new("pw");
        let out = temp.dir.join("custom-out");
        std::fs::create_dir_all(&out).unwrap();
        app.write_scripts(&out).unwrap();
        let install = std::fs::read_to_string(out.join("install-vm.sh")).unwrap();
        assert!(install.contains(
            "alice ALL=(root) /usr/bin/poweroff, /usr/bin/systemctl restart foo"
        ));
        let conf = std::fs::read_to_string(out.join("vm.conf")).unwrap();
        assert!(conf.contains("user=alice"));
        assert!(conf.contains("sudo=/usr/bin/poweroff, /usr/bin/systemctl restart foo"));
    }

    #[test]
    fn git_question_walks_through_the_prompt() {
        let mut temp = wizard_app("wizard-git");
        let app = &mut temp.app;
        app.step = Step::GitAsk;
        app.git_config_prompt = false;
        press(app, KeyCode::Char('y'));
        assert!(app.git);
        assert!(app.git_config_prompt);
        // Esc drops the config prompt first, then the initial question
        press(app, KeyCode::Esc);
        assert!(!app.git_config_prompt);
        assert_eq!(app.step, Step::GitAsk);
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::SudoCommands);

        // Esc from the openssh prompt goes back to the config prompt
        app.step = Step::GitAsk;
        app.git_config_prompt = false;
        app.git_ssh_prompt = true;
        app.git_ssh = true;
        press(app, KeyCode::Esc);
        assert!(!app.git_ssh_prompt);
        assert!(!app.git_ssh);
        assert!(app.git_config_prompt);

        // no to the config question still asks about openssh
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.git_config = Some("cfg".into());
        press(app, KeyCode::Char('n'));
        assert!(app.git_ssh_prompt);
        assert_eq!(app.step, Step::GitAsk);
        assert!(app.git_config.is_none());
        press(app, KeyCode::Char('n'));
        assert!(!app.git_ssh);
        assert_eq!(app.step, Step::GuiAsk);

        // yes to the config question then yes to openssh
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.git_ssh_prompt = false;
        press(app, KeyCode::Char('y'));
        assert!(app.git_ssh_prompt);
        assert!(!app.git_config_prompt);
        // the host either has a config or the warning is set
        assert!(app.git_config.is_some() || app.git_config_warning.is_some());
        press(app, KeyCode::Char('y'));
        assert!(app.git_ssh);
        assert!(!app.git_ssh_prompt);
        assert_eq!(app.step, Step::SshKey);
        // choosing a key continues to GUI; none is the default row
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::GuiAsk);
        assert_eq!(app.ssh_key, SshKeyChoice::None);

        app.step = Step::GitAsk;
        app.git_config_prompt = false;
        app.git_ssh_prompt = false;
        app.git_ssh = true;
        press(app, KeyCode::Char('n'));
        assert!(!app.git);
        assert!(!app.git_ssh);
        assert_eq!(app.step, Step::GuiAsk);
    }

    #[test]
    fn gui_editor_tool_keys() {
        let mut temp = wizard_app("wizard-tool-keys");
        let app = &mut temp.app;

        app.step = Step::GuiAsk;
        press(app, KeyCode::Char('y'));
        assert!(app.gui);
        assert_eq!(app.step, Step::EditorAsk);
        app.step = Step::GuiAsk;
        press(app, KeyCode::Char('n'));
        assert!(!app.gui);
        app.step = Step::GuiAsk;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::GitAsk);

        app.step = Step::EditorAsk;
        let idx = app.editor_index;
        press(app, KeyCode::Down);
        assert_eq!(app.editor_index, (idx + 1) % Editor::ALL.len());
        press(app, KeyCode::Up);
        assert_eq!(app.editor_index, idx);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.editor_index, Editor::ALL.len() - 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.editor_index, 0);
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ToolSelect);
        app.step = Step::EditorAsk;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::GuiAsk);

        // tool select
        app.step = Step::ToolSelect;
        app.tools = vec![tool("first"), tool("second")];
        app.tool_index = 0;
        press(app, KeyCode::Down);
        assert_eq!(app.tool_index, 1);
        press(app, KeyCode::Up);
        assert_eq!(app.tool_index, 0);
        press(app, KeyCode::Char('G'));
        assert_eq!(app.tool_index, 1);
        press(app, KeyCode::Char('g'));
        assert_eq!(app.tool_index, 0);
        press(app, KeyCode::Char('a'));
        assert_eq!(app.step, Step::ToolAdd);
        app.step = Step::ToolSelect;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::Packages);
        app.step = Step::ToolSelect;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::EditorAsk);

        // tool add
        app.step = Step::ToolAdd;
        app.tool_add_input = "abc".into();
        press(app, KeyCode::Char('d'));
        assert_eq!(app.tool_add_input, "abcd");
        press(app, KeyCode::Backspace);
        assert_eq!(app.tool_add_input, "abc");
        ctrl(app, 'u');
        assert_eq!(app.tool_add_input, "");
        app.tool_add_input = "my-tool".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::ToolSelect);
        app.step = Step::ToolAdd;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::ToolSelect);
    }

    #[test]
    fn packages_then_cache_question() {
        let mut temp = wizard_app("wizard-packages");
        let app = &mut temp.app;
        app.step = Step::Packages;
        app.packages_input = "git".into();
        app.cache_prompt_skip = false;

        press(app, KeyCode::Char(' '));
        assert_eq!(app.packages_input, "git ");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        assert_eq!(app.packages_input, "");
        assert!(app.packages.is_empty());

        app.packages_input = "git, curl".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.packages.len(), 2);
        assert_eq!(app.step, Step::CacheAsk);
        assert!(app.clean_cache);

        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Packages);

        app.step = Step::CacheAsk;
        press(app, KeyCode::Char('n'));
        assert!(!app.clean_cache);
        assert_eq!(app.step, Step::FileName);

        app.step = Step::CacheAsk;
        press(app, KeyCode::Char('d'));
        assert!(app.clean_cache);
        assert!(app.cache_prompt_skip);
        assert_eq!(app.step, Step::FileName);

        // skipping the question goes straight on
        app.step = Step::Packages;
        app.cache_prompt_skip = true;
        press(app, KeyCode::Enter);
        assert_eq!(app.step, Step::FileName);

        // a packages screen can go back to the tools
        app.step = Step::Packages;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::ToolSelect);
    }

    #[test]
    fn file_name_and_nickname_keys() {
        let mut temp = wizard_app("wizard-names");
        let app = &mut temp.app;
        app.step = Step::FileName;
        app.default_script = "run-10GB-I.sh".into();
        app.script_name.clear();
        app.nickname_input.clear();

        press(app, KeyCode::Char('a'));
        assert_eq!(app.script_name, "a");
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');

        // empty input uses the suggested name
        press(app, KeyCode::Enter);
        assert_eq!(app.script_name, "run-10GB-I.sh");
        assert_eq!(app.nickname_input, "run-10GB-I");
        assert_eq!(app.step, Step::Nickname);

        // a slash is refused
        app.step = Step::FileName;
        app.script_name = "a/b".into();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("/"));

        // nickname: empty falls back to the script name
        app.step = Step::Nickname;
        app.script_name = "run-x.sh".into();
        app.nickname_input.clear();
        press(app, KeyCode::Enter);
        assert_eq!(app.nickname_input, "run-x");
        assert_eq!(app.step, Step::Confirm);

        app.step = Step::Nickname;
        press(app, KeyCode::Char('x'));
        press(app, KeyCode::Backspace);
        ctrl(app, 'u');
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::FileName);
    }

    #[test]
    fn file_name_gets_sh_extension() {
        let mut temp = wizard_app("wizard-extension");
        let app = &mut temp.app;
        app.step = Step::FileName;
        app.script_name = "demo".into();
        app.nickname_input.clear();

        press(app, KeyCode::Enter);
        assert_eq!(app.script_name, "demo.sh");
        assert_eq!(app.nickname_input, "demo");
        assert_eq!(app.step, Step::Nickname);

        app.step = Step::FileName;
        app.script_name = "kept.sh".into();
        press(app, KeyCode::Enter);
        assert_eq!(app.script_name, "kept.sh");
    }

    #[test]
    fn confirm_saves_or_reports_the_problem() {
        let mut temp = wizard_app("wizard-confirm");
        let app = &mut temp.app;
        app.step = Step::Confirm;
        app.nickname_input = "demo".into();
        app.script_name = "run.sh".into();
        app.username = TextInput::new("sibox");
        app.password = TextInput::new("pw");
        app.root_password = TextInput::new("pw");
        app.disk_gib = Some(10);
        app.memory_gib = Some(4);
        app.usb_devices.clear();
        app.usb_selected.clear();

        // a file blocks the VM folder
        std::fs::write(app.vm_dir.join("demo"), "x").unwrap();
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("use the nickname"));
        std::fs::remove_file(app.vm_dir.join("demo")).unwrap();

        // an existing disk is refused
        write_qcow2(&app.wizard_disk_path(), 10);
        press(app, KeyCode::Enter);
        assert!(app.error.as_ref().unwrap().contains("already exists"));
        std::fs::remove_file(app.wizard_disk_path()).unwrap();

        // 's' writes the scripts without starting the install
        press(app, KeyCode::Char('s'));
        assert!(app.generated.is_some());
        assert!(app.install.is_none());
        assert!(app.error.is_none());

        // Esc goes back to the nickname
        app.step = Step::Confirm;
        press(app, KeyCode::Esc);
        assert_eq!(app.step, Step::Nickname);
    }
}
