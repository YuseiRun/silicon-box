use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
};

use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers},
    layout::{Position, Rect},
};

use crate::{
    disk, generate, host,
    input::{Mode, Outcome, TextInput},
    packages, profiles, registry, theme,
    usb::UsbDevice,
};

mod account;
mod duplicate;
mod edit;
mod install;
mod iso;
mod menus;
mod paths;
mod profile;
mod ssh;
mod state;
#[cfg(test)]
pub(crate) mod testing;
mod transfer;
mod update;
mod vm;
mod wizard;

pub(crate) use paths::sanitize_stem;
use paths::*;
pub use state::*;
pub use update::{AppUpdate, UpdateState};

pub struct App {
    pub step: Step,
    pub start_index: usize,
    pub edit_index: usize,
    pub list_index: usize,
    pub menu_index: usize,
    pub confirm_remove: Option<i64>,
    /// registry id of the VM opened from the list
    pub selected_vm: Option<i64>,
    /// cursor on the Delete VM choice screen
    pub delete_index: usize,
    /// true = delete the files too, false = only the registry entry
    pub delete_files: bool,
    /// name entered on the Duplicate VM screen
    pub duplicate_name_input: String,
    /// disk size (GiB) of the VM being duplicated
    pub duplicate_gib: Option<u64>,
    pub vms: Vec<registry::VmRecord>,
    pub registry: Option<registry::Registry>,
    pub import_input: String,
    pub relink_input: String,
    pub vm_dir: PathBuf,
    /// directory the VM scripts are read from and written to; the process
    /// working directory in normal use, overridden by tests
    pub work_dir: Option<PathBuf>,
    /// where the Arch ISO is kept
    pub iso_dir: PathBuf,
    /// result of the last "check for updates" run
    pub pacman_updates: Vec<String>,
    pub pacman_updates_error: Option<String>,
    pub iso_local_date: Option<String>,
    pub iso_latest_date: Option<String>,
    pub iso_check_error: Option<String>,
    /// old ISO waiting for the remove/keep answer (after a boot)
    pub iso_removal_prompt: Option<PathBuf>,
    /// ISO that the running update job will swap out
    pub pending_iso_old: Option<PathBuf>,
    pub extract_path: String,
    pub extract_dest: String,
    pub extract_command: String,
    pub extract_command_input: String,
    pub inject_input: String,
    pub inject_items: Vec<InjectItem>,
    pub inject_checked_for: String,
    pub inject_dest: String,
    pub extractions: Vec<registry::Extraction>,
    pub extract_index: usize,
    /// true = typing goes to the path input, false = history list focused
    pub extract_input_focus: bool,
    /// last lines of a failed extraction, kept for the path screen
    pub extract_tail: Vec<String>,
    /// set when the extraction would overwrite this destination path
    pub extract_overwrite: Option<String>,
    pub completions: Vec<String>,
    pub completion_index: usize,
    pub vim_mode: bool,
    pub banner: bool,
    pub theme_index: usize,
    pub theme_saved: usize,
    /// launch script the main loop should run, if any
    pub pending_run: Option<PathBuf>,
    /// in-app self-update state (release check, download, install)
    pub app_update: AppUpdate,
    /// set when the user accepted the restart after installing an update
    pub restart: Option<crate::update::install::RestartPlan>,
    pub scripts: Vec<String>,
    pub script_cursor: usize,
    pub settings_index: usize,
    /// min or recommended stats used for the language presets
    pub stats_mode: profiles::Variant,
    /// total RAM of this computer in GiB, when it can be detected
    pub system_ram_gib: Option<u64>,
    /// RAM value waiting for the "above 50% of host RAM" y/n answer
    pub ram_confirm: Option<u64>,
    pub defaults_index: usize,
    /// profile whose defaults are being edited (None = Generic Default)
    pub defaults_profile: Option<i64>,
    pub profiles: Vec<registry::ProfileRecord>,
    /// cursor in the Profiles menu (0 = Generic Default)
    pub profile_index: usize,
    /// cursor in the Profile step of the New VM wizard (0 = Generic Default)
    pub profile_select_index: usize,
    /// variant shown for each language pair in the profile lists
    pub profile_variants: std::collections::BTreeMap<String, profiles::Variant>,
    pub profile_name_input: String,
    pub profile_seed: ProfileSeed,
    pub profile_conflict: Option<ProfileConflict>,
    pub confirm_profile_remove: Option<i64>,
    /// profile the running New VM wizard pre-fills from
    pub wizard_profile: Option<i64>,
    /// profile used the last time, pre-selected in the wizard
    pub last_profile: Option<i64>,
    pub default_edit_input: String,
    pub default_edit_masked: bool,
    pub found_vm: Option<(PathBuf, u64)>,
    pub expand_input: String,
    pub disk_input: String,
    pub disk_gib: Option<u64>,
    /// free space (GiB) on the VM folder's filesystem, when detected
    pub free_disk_gib: Option<u64>,
    /// disk size waiting for the "less than 1 GiB left" y/n answer
    pub storage_confirm: Option<u64>,
    pub memory_input: String,
    pub memory_gib: Option<u64>,
    pub net_index: usize,
    pub usb_devices: Vec<UsbDevice>,
    pub usb_selected: Vec<bool>,
    pub usb_cursor: usize,
    pub want_usb: bool,
    /// udev rule install/remove waiting for the sudo password
    pub usb_prompt: Option<UsbRulePrompt>,
    pub username: TextInput,
    pub password: TextInput,
    pub root_password: TextInput,
    pub autologin: bool,
    /// comma-separated sudo command list in the New VM wizard
    pub sudo_commands_input: String,
    /// VM username shown on the Edit sudo commands screen
    pub edit_sudo_user: String,
    /// git was requested for the VM
    pub git: bool,
    /// import the host's global git config
    pub git_import_config: bool,
    /// the "import your config?" question is showing
    pub git_config_prompt: bool,
    /// install openssh for pulling/pushing over SSH
    pub git_ssh: bool,
    /// the "install openssh?" question is showing
    pub git_ssh_prompt: bool,
    /// the host's global git config, ready to be written into the VM
    pub git_config: Option<String>,
    /// the config could not be read: warn instead of failing
    pub git_config_warning: Option<String>,
    /// selected SSH key for the current wizard/edit/default flow
    pub ssh_key: SshKeyChoice,
    /// where the shared SSH key screen returns to
    pub ssh_key_origin: SshKeyOrigin,
    /// keys offered on the shared SSH key screen
    pub ssh_key_entries: Vec<host::SshKeyEntry>,
    pub ssh_key_index: usize,
    /// warning when a saved default key is no longer available
    pub ssh_key_warning: Option<String>,
    /// override for the host home used when discovering SSH keys (tests)
    pub ssh_home: Option<PathBuf>,
    /// override for the silicon-box SSH key library (tests)
    pub ssh_library: Option<PathBuf>,
    /// installing GUI tooling (weston + mesa)
    pub gui: bool,
    pub account_field: usize,
    pub packages_input: String,
    pub packages: Vec<packages::PackageCheck>,
    /// clean the unused yay/pacman cache after installing
    pub clean_cache: bool,
    /// the cache question was answered "don't ask again"
    pub cache_prompt_skip: bool,
    pub tools: Vec<ToolOption>,
    pub tool_index: usize,
    /// background pacman/AUR check for the tool list
    pub tools_loading: bool,
    pub tools_checked: bool,
    pub tools_rx: Option<Receiver<Vec<ToolOption>>>,
    /// package name typed on the "add a tool" screen
    pub tool_add_input: String,
    pub editor_index: usize,
    pub script_name: String,
    /// suggested name shown (dim) while the input is empty
    pub default_script: String,
    pub nickname_input: String,
    pub show_password: bool,
    pub show_root_password: bool,
    /// Click targets of the password eye toggles, set while drawing.
    pub eye_hits: [Option<Rect>; 2],
    pub error: Option<String>,
    pub notice: Option<String>,
    pub generated: Option<Vec<PathBuf>>,
    pub install: Option<InstallState>,
    /// vm.qcow2 existed when the install started; an older image is never
    /// deleted after a failed create
    pub install_disk_existed: bool,
    /// the half-written disk was deleted after the failure
    pub install_disk_removed: bool,
    /// log file written after a failed VM creation
    pub install_log_saved: Option<PathBuf>,
    /// asking whether the generated scripts should be deleted
    pub confirm_delete_scripts: bool,
    /// Ctrl+C was pressed once while a job runs: asking to press it again
    pub quit_confirm: bool,
    pub quit: bool,
}

impl App {
    pub fn new(usb_devices: Vec<UsbDevice>) -> Self {
        Self::with_registry(usb_devices, registry::Registry::open().ok())
    }

    /// Build an app around a given registry (a temp database in tests).
    pub(crate) fn with_registry(
        usb_devices: Vec<UsbDevice>,
        registry: Option<registry::Registry>,
    ) -> Self {
        let usb_selected = vec![false; usb_devices.len()];
        let vim_mode = registry.as_ref().map(|r| r.vim_mode()).unwrap_or(false);
        let banner = registry
            .as_ref()
            .and_then(|r| r.setting("banner"))
            .map(|value| value != "0")
            .unwrap_or(true);
        let vm_dir = registry
            .as_ref()
            .and_then(|registry| registry.setting("vm_dir"))
            .map(PathBuf::from)
            .unwrap_or_else(default_vm_dir);
        let theme_index = registry
            .as_ref()
            .and_then(|r| r.setting("theme"))
            .and_then(|name| theme::index_of(&name))
            .unwrap_or(0);
        theme::set_theme(theme::THEMES[theme_index]);
        let vms = registry
            .as_ref()
            .and_then(|r| r.vms().ok())
            .unwrap_or_default();
        let profiles = registry
            .as_ref()
            .and_then(|r| r.profiles().ok())
            .unwrap_or_default();
        let last_profile = registry
            .as_ref()
            .and_then(|r| r.setting("last_profile"))
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|id| profiles.iter().any(|profile| profile.id == *id));
        let get = |key: &str| registry.as_ref().and_then(|registry| registry.setting(key));
        let disk_input = get("default_disk").unwrap_or_else(|| INITIAL_DISK.to_string());
        let memory_input = get("default_ram").unwrap_or_else(|| INITIAL_RAM.to_string());
        let username = get("default_user").unwrap_or_else(|| INITIAL_USER.to_string());
        let password = get("default_password").unwrap_or_else(|| INITIAL_PASSWORD.to_string());
        let packages_input = get("default_packages").unwrap_or_default();
        let stats_mode = get("stats_mode")
            .map(|value| match value.as_str() {
                "recommended" => profiles::Variant::Recommended,
                _ => profiles::Variant::Min,
            })
            .unwrap_or(profiles::Variant::Min);
        let cache_prompt_skip = get("cache_cleanup_skip")
            .map(|value| value == "1")
            .unwrap_or(false);
        let system_ram_gib = host::total_ram_gib();
        let free_disk_gib = host::free_disk_gib(&vm_dir);
        let extract_dest = get("default_extract_dest").unwrap_or_else(default_extract_dest);
        let iso_dir = registry
            .as_ref()
            .and_then(|registry| registry.iso_dir())
            .unwrap_or_else(generate::default_iso_dir);
        Self {
            step: Step::Start,
            start_index: 0,
            edit_index: 0,
            list_index: 0,
            menu_index: 0,
            confirm_remove: None,
            selected_vm: None,
            delete_index: 0,
            delete_files: false,
            duplicate_name_input: String::new(),
            duplicate_gib: None,
            vms,
            registry,
            import_input: String::new(),
            relink_input: String::new(),
            vm_dir,
            work_dir: None,
            iso_dir,
            pacman_updates: Vec::new(),
            pacman_updates_error: None,
            iso_local_date: None,
            iso_latest_date: None,
            iso_check_error: None,
            iso_removal_prompt: None,
            pending_iso_old: None,
            extract_path: "/home".to_string(),
            extract_dest: extract_dest.clone(),
            extract_command: DEFAULT_EXTRACT_COMMAND.to_string(),
            extract_command_input: String::new(),
            inject_input: String::new(),
            inject_items: Vec::new(),
            inject_checked_for: String::new(),
            inject_dest: String::new(),
            extractions: Vec::new(),
            extract_index: 0,
            extract_input_focus: true,
            extract_tail: Vec::new(),
            extract_overwrite: None,
            completions: Vec::new(),
            completion_index: 0,
            vim_mode,
            banner,
            theme_index,
            theme_saved: theme_index,
            pending_run: None,
            app_update: AppUpdate::new(),
            restart: None,
            scripts: Vec::new(),
            script_cursor: 0,
            settings_index: 0,
            stats_mode,
            system_ram_gib,
            ram_confirm: None,
            defaults_index: 0,
            defaults_profile: None,
            profiles,
            profile_index: 0,
            profile_select_index: 0,
            profile_variants: std::collections::BTreeMap::new(),
            profile_name_input: String::new(),
            profile_seed: ProfileSeed::Generic,
            profile_conflict: None,
            confirm_profile_remove: None,
            wizard_profile: None,
            last_profile,
            default_edit_input: String::new(),
            default_edit_masked: false,
            found_vm: disk::find_vm(&cwd()),
            expand_input: String::new(),
            disk_input,
            disk_gib: None,
            free_disk_gib,
            storage_confirm: None,
            memory_input,
            memory_gib: None,
            net_index: 1, // Internet only
            usb_devices,
            usb_selected,
            usb_cursor: 0,
            want_usb: false,
            usb_prompt: None,
            username: TextInput::new(&username),
            password: TextInput::new(&password),
            root_password: TextInput::new(&password),
            autologin: true,
            sudo_commands_input: String::new(),
            edit_sudo_user: String::new(),
            git: false,
            git_import_config: false,
            git_config_prompt: false,
            git_ssh: false,
            git_ssh_prompt: false,
            git_config: None,
            git_config_warning: None,
            ssh_key: SshKeyChoice::None,
            ssh_key_origin: SshKeyOrigin::Wizard,
            ssh_key_entries: Vec::new(),
            ssh_key_index: 0,
            ssh_key_warning: None,
            ssh_home: None,
            ssh_library: None,
            gui: false,
            account_field: 0,
            packages_input,
            packages: Vec::new(),
            clean_cache: true,
            cache_prompt_skip,
            tools: Vec::new(),
            tool_index: 0,
            tools_loading: false,
            tools_checked: false,
            tools_rx: None,
            tool_add_input: String::new(),
            editor_index: 1, // vim
            script_name: String::new(),
            default_script: String::new(),
            nickname_input: String::new(),
            show_password: false,
            show_root_password: false,
            eye_hits: [None, None],
            error: None,
            notice: None,
            generated: None,
            install: None,
            install_disk_existed: false,
            install_disk_removed: false,
            install_log_saved: None,
            confirm_delete_scripts: false,
            quit_confirm: false,
            quit: false,
        }
    }

    pub fn net_mode(&self) -> NetMode {
        NetMode::ALL[self.net_index]
    }

    /// Folder for the scripts and files of the VM being worked on.
    fn work_dir(&self) -> PathBuf {
        self.work_dir.clone().unwrap_or_else(cwd)
    }

    pub fn selected_usbs(&self) -> Vec<&UsbDevice> {
        self.usb_devices
            .iter()
            .zip(&self.usb_selected)
            .filter(|(_, selected)| **selected)
            .map(|(device, _)| device)
            .collect()
    }

    pub fn selected_usb_count(&self) -> usize {
        self.usb_selected
            .iter()
            .filter(|selected| **selected)
            .count()
    }

    /// Click on one of the password eye toggles.
    pub fn handle_mouse(&mut self, column: u16, row: u16) {
        if self.step != Step::Account {
            return;
        }
        let clicked = self.eye_hits.iter().position(|hit| {
            hit.map(|rect| rect.contains(Position::new(column, row)))
                .unwrap_or(false)
        });
        if let Some(index) = clicked {
            if index == 0 {
                self.show_password = !self.show_password;
            } else {
                self.show_root_password = !self.show_root_password;
            }
            self.focus_field(index + 1);
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if self.handle_update_key(key) {
            return;
        }
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Ctrl+C works everywhere: in text inputs it would otherwise be
        // typed as a plain 'c'
        if code == KeyCode::Char('c') && ctrl {
            self.handle_quit();
            return;
        }
        // any other key cancels a pending "press ctrl+c again"
        self.quit_confirm = false;
        match self.step {
            Step::Start => self.key_start(key),
            Step::List => self.key_list(key),
            Step::Settings => self.key_settings(key),
            Step::Updates => self.key_updates(key),
            Step::Themes => self.key_themes(key),
            Step::Defaults => self.key_defaults(key),
            Step::DefaultEdit => self.key_default_edit(key),
            Step::Profiles => self.key_profiles(key),
            Step::ProfileSelect => self.key_profile_select(key),
            Step::ProfileName => self.key_profile_name(key),
            Step::ProfileConflict => self.key_profile_conflict(key),
            Step::VmMenu => self.key_vm_menu(key),
            Step::DeleteVm => self.key_delete_vm(key),
            Step::ConfirmDelete => self.key_confirm_delete(key),
            Step::DuplicateConfirm => self.key_duplicate_confirm(key),
            Step::DuplicateName => self.key_duplicate_name(key),
            Step::UpdateRulesConfirm => self.key_update_rules_confirm(key),
            Step::RelinkPath => self.key_relink_path(key),
            Step::ImportPath => self.key_import_path(key),
            Step::ExtractPath => self.key_extract_path(key),
            Step::ExtractDest if self.extract_overwrite.is_some() => match code {
                KeyCode::Enter => {
                    self.extract_overwrite = None;
                    self.start_extract();
                }
                _ => self.extract_overwrite = None,
            },
            Step::ExtractDest => self.key_extract_dest(key),
            Step::ExtractCommand => self.key_extract_command(key),
            Step::RamSize => self.key_ram_size(key),
            Step::ConnectScript => self.key_connect_script(key),
            Step::EditNickname => self.key_edit_nickname(key),
            Step::EditSudo => self.key_edit_sudo(key),
            Step::EditMemory => self.key_edit_memory(key),
            Step::EditMenu => self.key_edit_menu(key),
            Step::EditUsb => self.key_edit_usb(key),
            Step::UsbSudo => self.handle_usb_sudo_key(key),
            Step::EditNet => self.key_edit_net(key),
            Step::ExpandSize => self.key_expand_size(key),
            Step::DiskSize => self.key_disk_size(key),
            Step::Network => self.key_network(key),
            Step::UsbAsk => self.key_usb_ask(key),
            Step::UsbSelect => self.key_usb_select(key),
            Step::Account => self.handle_account_key(key),
            Step::SudoCommands => self.key_sudo_commands(key),
            Step::GitAsk => self.key_git_ask(key),
            Step::SshKey => self.key_ssh_key(key),
            Step::GuiAsk => self.key_gui_ask(key),
            Step::EditorAsk => self.key_editor_ask(key),
            Step::ToolSelect => self.key_tool_select(key),
            Step::ToolAdd => self.key_tool_add(key),
            Step::Packages => self.key_packages(key),
            Step::CacheAsk => self.key_cache_ask(key),
            Step::InjectPaths => self.key_inject_paths(key),
            Step::InjectDest => self.key_inject_dest(key),
            Step::FileName => self.key_file_name(key),
            Step::Nickname => self.key_nickname(key),
            Step::Confirm => self.key_confirm(key),
            Step::Installing => self.key_installing(key),
            Step::Done => self.key_done(key),
        }
    }

    pub(super) fn key_done(&mut self, key: KeyEvent) {
        let code = key.code;
        {
            if self.confirm_delete_scripts {
                match code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => {
                        self.delete_generated_scripts();
                        self.confirm_delete_scripts = false;
                    }
                    KeyCode::Char('n') | KeyCode::Char('N') => {
                        self.confirm_delete_scripts = false;
                    }
                    _ => {}
                }
                return;
            }
            if let Some(old) = self.iso_removal_prompt.clone() {
                match code {
                    KeyCode::Char('y') | KeyCode::Char('Y') => self.remove_old_iso(&old),
                    KeyCode::Char('n') | KeyCode::Char('N') => self.keep_old_iso(&old),
                    KeyCode::Esc => self.quit = true,
                    _ => {}
                }
            } else {
                match code {
                    KeyCode::Esc => self.quit = true,
                    _ => {
                        // back to the start menu instead of exiting
                        self.step = Step::Start;
                        self.start_index = 0;
                        self.error = None;
                        self.notice = None;
                        self.install = None;
                        self.install_log_saved = None;
                        self.confirm_delete_scripts = false;
                    }
                }
            }
        }
    }
    /// Handle pasted text. The inject step splits pasted files and separates
    /// them with commas; elsewhere the paste replays as ordinary keystrokes.
    pub fn handle_paste(&mut self, text: &str) {
        match self.step {
            Step::InjectPaths => {
                // the input opens in the home folder: pasted files replace
                // that untouched prefix instead of getting it prepended
                let start = self.inject_start_input();
                if !start.is_empty() && self.inject_input == start {
                    self.inject_input.clear();
                }
                let mut added = false;
                for raw in text.split([',', '\n', '\r']) {
                    let mut path = clean_pasted_path(raw);
                    if path.is_empty() {
                        continue;
                    }
                    // drop the folder the input already shows from the pasted
                    // path, so $HOME is never added twice
                    let segment = self
                        .inject_input
                        .rsplit(',')
                        .next()
                        .unwrap_or("")
                        .trim_start()
                        .to_string();
                    let base = if segment.is_empty() {
                        start.clone()
                    } else {
                        segment
                    };
                    if base.ends_with('/') {
                        if let Some(rest) = path.strip_prefix(&base) {
                            if !rest.is_empty() {
                                path = rest.to_string();
                            }
                        }
                    }
                    // a name pasted after a trailing / extends that folder
                    let extends_folder = self.inject_input.ends_with('/') && !path.starts_with('/');
                    if !self.inject_input.is_empty()
                        && !self.inject_input.ends_with(',')
                        && !self.inject_input.ends_with(' ')
                        && !extends_folder
                    {
                        self.inject_input.push_str(", ");
                    }
                    self.inject_input.push_str(&path);
                    added = true;
                }
                if added {
                    // leave a separator ready for the next path
                    if self.inject_input.ends_with(',') {
                        self.inject_input.push(' ');
                    } else if !self.inject_input.ends_with(", ") {
                        self.inject_input.push_str(", ");
                    }
                }
                self.refresh_completions();
            }
            Step::InjectDest => {
                // the destination is a single line inside the VM
                for c in text.chars().filter(|c| !c.is_control()) {
                    self.inject_dest.push(c);
                }
            }
            _ => {
                for c in text.chars() {
                    match c {
                        '\r' => {}
                        '\n' => self.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                        c if !c.is_control() => {
                            self.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE))
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Where new VMs are stored by default (per platform).
pub fn default_vm_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("silicon-box")
            .join("vms");
    }
    #[cfg(target_os = "windows")]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("silicon-box").join("vms");
    }
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("silicon-box").join("vms")
}

/// The user's home folder, when the platform tells us.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|home| !home.as_os_str().is_empty())
}

/// Where extracted files go by default: the user's home folder.
pub fn default_extract_dest() -> String {
    home_dir()
        .map(|home| home.display().to_string())
        .unwrap_or_else(|| "extracted".to_string())
}

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{edit::*, profile::*, transfer::*};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn temp_registry(name: &str) -> (registry::Registry, PathBuf) {
        let path =
            std::env::temp_dir().join(format!("silicon-box-{name}-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        (registry::Registry::open_at(&path).unwrap(), path)
    }

    #[test]
    fn presets_seed_into_a_registry() {
        let (registry, path) = temp_registry("presets");
        registry.set_setting("default_user", "sibox").unwrap();
        assert_eq!(restore_presets(&registry), profiles::PRESETS.len());
        let saved = registry.profiles().unwrap();
        assert_eq!(saved.len(), profiles::PRESETS.len());

        let rust = saved
            .iter()
            .find(|profile| profile.name == "Rust (recommended)")
            .unwrap();
        assert_eq!(
            registry.profile_setting(rust.id, "default_ram"),
            Some("8".into())
        );
        assert_eq!(
            registry.profile_setting(rust.id, "default_packages"),
            Some("rustup".into())
        );
        // the other defaults are copied from Generic Default
        assert_eq!(
            registry.profile_setting(rust.id, "default_user"),
            Some("sibox".into())
        );

        // a second run adds nothing
        assert_eq!(restore_presets(&registry), 0);
        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn choosing_a_profile_prefills_the_wizard() {
        let (registry, path) = temp_registry("prefill");
        registry.set_setting("default_disk", "20").unwrap();
        let id = registry.add_profile("Rust").unwrap();
        registry
            .set_profile_setting(id, "default_disk", "30")
            .unwrap();
        registry
            .set_profile_setting(id, "default_ram", "8")
            .unwrap();
        registry
            .set_profile_setting(id, "default_packages", "rustup")
            .unwrap();

        let mut app = App::with_registry(vec![], Some(registry));
        app.start_new_vm();
        // plenty of free space: the profile's 30 GiB disk is not capped
        app.free_disk_gib = Some(64);
        assert_eq!(app.step, Step::ProfileSelect);
        let index = app
            .profiles
            .iter()
            .position(|profile| profile.id == id)
            .unwrap()
            + 1;
        app.choose_profile(index);
        assert_eq!(app.step, Step::DiskSize);
        assert_eq!(app.disk_input, "30");
        assert_eq!(app.memory_input, "8");
        assert_eq!(app.packages_input, "rustup");

        // Generic Default goes back to the plain settings
        app.choose_profile(0);
        assert_eq!(app.disk_input, "20");
        assert_eq!(app.memory_input, INITIAL_RAM);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn stats_mode_defaults_to_min_and_persists() {
        let (registry, path) = temp_registry("stats-mode");
        let mut app = App::with_registry(vec![], Some(registry));
        assert_eq!(app.stats_mode, profiles::Variant::Min);
        app.toggle_stats_mode();
        assert_eq!(app.stats_mode, profiles::Variant::Recommended);
        drop(app);

        let registry = registry::Registry::open_at(&path).unwrap();
        let app = App::with_registry(vec![], Some(registry));
        assert_eq!(app.stats_mode, profiles::Variant::Recommended);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_settings_menu_toggles_stats() {
        let (registry, path) = temp_registry("settings-stats");
        let mut app = App::with_registry(vec![], Some(registry));
        app.step = Step::Settings;
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.settings_index, 1);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.stats_mode, profiles::Variant::Recommended);
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.settings_index, 0);
        // wraps around the whole menu
        app.handle_key(key(KeyCode::Up));
        assert_eq!(app.settings_index, SETTINGS_ITEMS - 1);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn preset_choices_use_their_own_stats() {
        let (registry, path) = temp_registry("stats-toggle");
        registry.set_setting("default_user", "sibox").unwrap();
        restore_presets(&registry);
        let mut app = App::with_registry(vec![], Some(registry));
        app.system_ram_gib = Some(64);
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
        let min_row = rows.iter().position(|row| row.contains(min_id)).unwrap() + 1;
        let rec_row = rows.iter().position(|row| row.contains(rec_id)).unwrap() + 1;

        // the active row variant wins, regardless of the Profile stats default
        app.stats_mode = profiles::Variant::Min;
        app.profile_variants
            .insert("Rust".into(), profiles::Variant::Recommended);
        app.choose_profile(rec_row);
        assert_eq!(app.disk_input, "30");
        assert_eq!(app.memory_input, "8");

        app.stats_mode = profiles::Variant::Recommended;
        app.profile_variants
            .insert("Rust".into(), profiles::Variant::Min);
        app.choose_profile(min_row);
        assert_eq!(app.disk_input, "10");
        assert_eq!(app.memory_input, "4");

        // edits to the selected profile are respected
        app.registry
            .as_ref()
            .unwrap()
            .set_profile_setting(min_id, "default_ram", "6")
            .unwrap();
        app.choose_profile(min_row);
        assert_eq!(app.memory_input, "6");
        assert_eq!(app.disk_input, "10");
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_recommended_prefill_is_capped_at_half_the_host_ram() {
        let (registry, path) = temp_registry("ram-cap");
        registry.set_setting("default_user", "sibox").unwrap();
        restore_presets(&registry);
        let mut app = App::with_registry(vec![], Some(registry));
        app.system_ram_gib = Some(12); // half = 6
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
        let min_row = rows.iter().position(|row| row.contains(min_id)).unwrap() + 1;
        let rec_row = rows.iter().position(|row| row.contains(rec_id)).unwrap() + 1;
        app.profile_variants
            .insert("Rust".into(), profiles::Variant::Recommended);
        app.choose_profile(rec_row);
        assert_eq!(app.memory_input, "6");
        assert_eq!(app.disk_input, "30");

        // the min is kept when even it is above half: it is the requirement
        app.system_ram_gib = Some(6); // half = 3
        app.profile_variants
            .insert("Rust".into(), profiles::Variant::Min);
        app.choose_profile(min_row);
        assert_eq!(app.memory_input, "4");
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn ram_above_half_needs_a_confirmation() {
        let (registry, path) = temp_registry("ram-confirm");
        let mut app = App::with_registry(vec![], Some(registry));
        app.system_ram_gib = Some(8); // half = 4
        app.step = Step::RamSize;
        app.memory_input = "6".into();

        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.ram_confirm, Some(6));
        assert_eq!(app.step, Step::RamSize);
        assert_eq!(app.memory_gib, None);

        // no goes back to editing
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.ram_confirm, None);

        // yes accepts the value
        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.memory_gib, Some(6));
        assert_eq!(app.step, Step::Network);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn disk_guard_keeps_a_margin() {
        assert_eq!(recommended_disk_gib(27), 13);
        assert_eq!(recommended_disk_gib(10), 4);
        assert_eq!(recommended_disk_gib(0), 0);
        assert_eq!(disk_guard(27, 10), DiskVerdict::Ok);
        assert_eq!(disk_guard(27, 14), DiskVerdict::Tight);
        assert_eq!(disk_guard(10, 10), DiskVerdict::Tight);
        assert_eq!(disk_guard(10, 11), DiskVerdict::TooLarge);
    }

    #[test]
    fn the_disk_prefill_is_capped_to_the_free_space() {
        let (registry, path) = temp_registry("disk-cap");
        let mut app = App::with_registry(vec![], Some(registry));
        app.free_disk_gib = Some(27);
        app.disk_input = "30".into();
        app.cap_disk_to_free_space();
        assert_eq!(app.disk_input, "13");

        // a value that fits keeps its size
        app.free_disk_gib = Some(64);
        app.disk_input = "30".into();
        app.cap_disk_to_free_space();
        assert_eq!(app.disk_input, "30");
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_disk_above_the_free_space_is_refused() {
        let (registry, path) = temp_registry("disk-block");
        let mut app = App::with_registry(vec![], Some(registry));
        app.free_disk_gib = Some(8);
        app.step = Step::DiskSize;
        app.disk_input = "10".into();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.step, Step::DiskSize);
        assert_eq!(app.disk_gib, None);
        assert!(app.error.as_deref().unwrap().contains("new machine"));
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_tight_disk_asks_first() {
        let (registry, path) = temp_registry("disk-tight");
        let mut app = App::with_registry(vec![], Some(registry));
        app.free_disk_gib = Some(20);
        app.step = Step::DiskSize;
        app.disk_input = "15".into();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.storage_confirm, Some(15));
        assert_eq!(app.step, Step::DiskSize);

        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.storage_confirm, None);

        app.handle_key(key(KeyCode::Enter));
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.disk_gib, Some(15));
        assert_eq!(app.step, Step::RamSize);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn ram_larger_than_the_host_is_refused() {
        let (registry, path) = temp_registry("ram-block");
        let mut app = App::with_registry(vec![], Some(registry));
        app.system_ram_gib = Some(8);
        app.step = Step::RamSize;
        app.memory_input = "8".into();
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.step, Step::RamSize);
        assert_eq!(app.memory_gib, None);
        assert_eq!(app.ram_confirm, None);
        assert!(app.error.as_deref().unwrap().contains("new machine"));
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn the_git_step_asks_two_questions_and_backs_out() {
        let (registry, path) = temp_registry("git-step");
        let mut app = App::with_registry(vec![], Some(registry));

        // git: no goes straight on
        app.step = Step::GitAsk;
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(!app.git);

        // git: yes opens the config question; Esc backs out one question
        app.step = Step::GitAsk;
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.git);
        assert!(app.git_config_prompt);
        app.handle_key(key(KeyCode::Esc));
        assert!(!app.git_config_prompt);
        assert_eq!(app.step, Step::GitAsk);

        // the git question backs to the sudo command step
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.step, Step::SudoCommands);

        // config: no still asks about openssh, then continues
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.handle_key(key(KeyCode::Char('n')));
        assert!(app.git_ssh_prompt);
        assert_eq!(app.step, Step::GitAsk);
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(!app.git_import_config);
        assert!(!app.git_ssh);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn importing_the_git_config_reads_the_host_file() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-git-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let config = dir.join("gitconfig");
        std::fs::write(&config, "[user]\n\tname = Test\n").unwrap();
        // SAFETY: this is the only test that touches GIT_CONFIG_GLOBAL, and
        // nothing else reads it while it is set.
        unsafe { std::env::set_var("GIT_CONFIG_GLOBAL", &config) };

        let (registry, path) = temp_registry("git-import");
        let mut app = App::with_registry(vec![], Some(registry));
        app.step = Step::GitAsk;
        app.handle_key(key(KeyCode::Char('y')));
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.git_ssh_prompt);
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.step, Step::SshKey);
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(app.git_import_config);
        assert!(app.git_ssh);
        assert_eq!(app.git_config.as_deref(), Some("[user]\n\tname = Test\n"));
        assert_eq!(app.git_config_warning, None);

        // a missing config warns instead of failing
        // SAFETY: as above; the value is only read by this test.
        unsafe { std::env::set_var("GIT_CONFIG_GLOBAL", dir.join("missing")) };
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.git_ssh_prompt = false;
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.git_ssh_prompt);
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(!app.git_import_config);
        assert!(!app.git_ssh);
        assert_eq!(app.git_config, None);
        assert!(
            app.git_config_warning
                .as_deref()
                .unwrap()
                .contains("use Inject")
        );

        // SAFETY: as above; the test is done reading the variable.
        unsafe { std::env::remove_var("GIT_CONFIG_GLOBAL") };
        drop(app);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_cache_prompt_defaults_to_yes_and_can_be_skipped() {
        let (registry, path) = temp_registry("cache-prompt");
        let mut app = App::with_registry(vec![], Some(registry));

        // yes cleans, no keeps
        app.step = Step::CacheAsk;
        app.handle_key(key(KeyCode::Char('n')));
        assert!(!app.clean_cache);
        app.step = Step::CacheAsk;
        app.handle_key(key(KeyCode::Char('y')));
        assert!(app.clean_cache);

        // d remembers to clean and stops asking
        app.step = Step::CacheAsk;
        app.handle_key(key(KeyCode::Char('d')));
        assert!(app.clean_cache);
        assert!(app.cache_prompt_skip);
        drop(app);

        let registry = registry::Registry::open_at(&path).unwrap();
        assert_eq!(registry.setting("cache_cleanup_skip"), Some("1".into()));
        let mut app = App::with_registry(vec![], Some(registry));
        assert!(app.cache_prompt_skip);

        // the Settings entry clears it
        app.toggle_cache_prompt();
        assert!(!app.cache_prompt_skip);
        drop(app);

        let registry = registry::Registry::open_at(&path).unwrap();
        assert_eq!(registry.setting("cache_cleanup_skip"), None);
        drop(registry);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn packages_go_to_the_cache_prompt_unless_skipped() {
        let (registry, path) = temp_registry("cache-skip");
        let mut app = App::with_registry(vec![], Some(registry));

        app.step = Step::Packages;
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.step, Step::CacheAsk);

        app.cache_prompt_skip = true;
        app.step = Step::Packages;
        app.handle_key(key(KeyCode::Enter));
        assert_eq!(app.step, Step::FileName);
        assert!(app.clean_cache);
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn duplicate_profile_names_offer_versions() {
        let (registry, path) = temp_registry("conflict");
        let mut app = App::with_registry(vec![], Some(registry));
        app.profile_name_input = "Rust".into();
        app.profile_seed = ProfileSeed::Generic;
        app.submit_profile_name();
        assert_eq!(app.step, Step::Defaults);
        assert_eq!(app.profiles.len(), 1);
        let first = app.profiles[0].id;

        // names collide case-insensitively
        app.profile_name_input = "rust".into();
        app.submit_profile_name();
        assert_eq!(app.step, Step::ProfileConflict);
        assert_eq!(app.conflict_version_name(), "rust v2");
        app.resolve_profile_conflict(false);
        assert_eq!(app.profiles.len(), 2);
        assert!(app.profiles.iter().any(|profile| profile.name == "rust v2"));

        // overwrite keeps the original profile
        app.profile_name_input = "Rust".into();
        app.submit_profile_name();
        app.resolve_profile_conflict(true);
        assert_eq!(app.profiles.len(), 2);
        assert_eq!(app.defaults_profile, Some(first));
        drop(app);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn maps_installer_output_to_stages() {
        assert_eq!(
            stage_for_line(Job::Install, ">> creating vm.qcow2 (10G)"),
            Some(0)
        );
        assert_eq!(
            stage_for_line(Job::Install, ">> extracting kernel and initrd"),
            Some(1)
        );
        assert_eq!(
            stage_for_line(Job::Install, ">> booting the installer VM"),
            Some(2)
        );
        assert_eq!(
            stage_for_line(Job::Install, "### [guest] partitioning"),
            Some(3)
        );
        assert_eq!(
            stage_for_line(Job::Install, "### [guest] pacstrap"),
            Some(4)
        );
        assert_eq!(
            stage_for_line(Job::Install, "### [guest] target setup"),
            Some(5)
        );
        assert_eq!(
            stage_for_line(Job::Install, "### [target] opencode"),
            Some(6)
        );
        assert_eq!(
            stage_for_line(Job::Install, "### [target] rust toolchain"),
            None
        );
        assert_eq!(stage_for_line(Job::Install, ">> install finished"), None);

        assert_eq!(
            stage_for_line(Job::Expand, ">> growing vm.qcow2 to 20G"),
            Some(0)
        );
        assert_eq!(
            stage_for_line(Job::Expand, "### [guest] filesystem"),
            Some(4)
        );
        assert_eq!(stage_for_line(Job::Expand, "### EXPAND_OK"), None);

        assert_eq!(
            stage_for_line(Job::EditNet, ">> extracting kernel and initrd"),
            Some(0)
        );
        assert_eq!(
            stage_for_line(Job::EditNet, ">> booting the appliance VM"),
            Some(1)
        );
        assert_eq!(
            stage_for_line(Job::EditNet, "### [guest] firewall"),
            Some(2)
        );
        assert_eq!(stage_for_line(Job::EditNet, "### EDIT_NET_OK"), None);

        assert_eq!(
            stage_for_line(Job::UpdateIso, ">> downloading the new Arch ISO"),
            Some(0)
        );
        assert_eq!(
            stage_for_line(Job::UpdateIso, ">> swapping in the new ISO"),
            Some(1)
        );
        assert_eq!(stage_for_line(Job::UpdateIso, ">> update finished"), None);

        assert_eq!(stage_for_line(Job::Install, "random noise"), None);
    }

    #[test]
    fn imported_paths_are_absolute() {
        let dir = std::env::temp_dir().join(format!("silicon-box-path-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let image = dir.join("vm.qcow2");
        std::fs::write(&image, b"QFI\xfb").unwrap();

        let resolved = absolute_path("vm.qcow2", &dir).unwrap();
        assert!(resolved.is_absolute());
        assert_eq!(resolved, image.canonicalize().unwrap());

        // an absolute path works from anywhere
        let from_elsewhere = absolute_path(image.to_str().unwrap(), Path::new("/")).unwrap();
        assert_eq!(from_elsewhere, image.canonicalize().unwrap());

        // missing paths still resolve absolute, but do not exist
        let missing = absolute_path("missing.qcow2", &dir).unwrap();
        assert!(missing.is_absolute());
        assert!(!missing.exists());

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn completes_host_paths() {
        let dir = std::env::temp_dir().join(format!("silicon-box-comp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("usr")).unwrap();
        fs::write(dir.join("usr-file"), "").unwrap();

        let completions = host_completions(&format!("{}/us", dir.display()), &dir);
        assert!(completions.iter().any(|c| c.ends_with("usr/")));
        assert!(completions.iter().any(|c| c.ends_with("usr-file")));

        // trailing slash lists the (empty) directory
        let completions = host_completions(&format!("{}/usr/", dir.display()), &dir);
        assert!(completions.is_empty());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn inject_paste_separates_files_with_commas() {
        let mut app = App::with_registry(vec![], None);
        app.step = Step::InjectPaths;

        app.handle_paste("/home/a.png\n/home/b.png\n");
        assert_eq!(app.inject_input, "/home/a.png, /home/b.png, ");

        // pasting more keeps the entries separated
        app.handle_paste("/home/c.png");
        assert_eq!(app.inject_input, "/home/a.png, /home/b.png, /home/c.png, ");

        // a paste of junk changes nothing
        let before = app.inject_input.clone();
        app.handle_paste(" \n ");
        assert_eq!(app.inject_input, before);
    }

    #[test]
    fn inject_paste_decodes_file_uris() {
        let mut app = App::with_registry(vec![], None);
        app.step = Step::InjectPaths;

        app.handle_paste("file:///tmp/my%20file.txt\n'/tmp/other file.txt'");
        assert_eq!(app.inject_input, "/tmp/my file.txt, /tmp/other file.txt, ");

        // plain paths with % are left alone
        app.inject_input.clear();
        app.handle_paste("/tmp/50%off");
        assert_eq!(app.inject_input, "/tmp/50%off, ");
    }

    #[test]
    fn inject_completion_targets_the_last_segment() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-inject-comp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("usr")).unwrap();
        fs::write(dir.join("usr-file"), "").unwrap();

        let first = format!("{}/first", dir.display());
        let mut app = App::with_registry(vec![], None);
        app.step = Step::InjectPaths;
        app.inject_input = format!("{first}, {}/us", dir.display());
        app.refresh_completions();
        assert!(app.completions.iter().any(|c| c.ends_with("usr/")));

        // accepting a folder keeps the earlier entry and keeps completing
        let index = app
            .completions
            .iter()
            .position(|c| c.ends_with("usr/"))
            .unwrap();
        app.completion_index = index;
        app.accept_completion();
        assert_eq!(app.inject_input, format!("{first}, {}/usr/", dir.display()));

        // accepting a file appends the separator for the next path
        app.inject_input = format!("{}/us", dir.display());
        app.refresh_completions();
        let index = app
            .completions
            .iter()
            .position(|c| c.ends_with("usr-file"))
            .unwrap();
        app.completion_index = index;
        app.accept_completion();
        assert_eq!(app.inject_input, format!("{}/usr-file, ", dir.display()));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dedupes_but_keeps_failures() {
        let entry = |id, path: &str, success| registry::Extraction {
            id,
            path: path.to_string(),
            dest: "out".to_string(),
            success,
        };
        // newest first
        let entries = vec![
            entry(4, "/a", true),
            entry(3, "/a", false),
            entry(2, "/a", true),
            entry(1, "/b", true),
        ];
        let deduped = dedupe_extractions(entries);
        assert_eq!(
            deduped.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![4, 3, 1]
        );
    }

    #[test]
    fn net_mode_keys_roundtrip() {
        for mode in NetMode::ALL {
            assert_eq!(NetMode::from_key(mode.key()), Some(mode));
        }
        assert_eq!(NetMode::from_key("bogus"), None);
    }

    #[test]
    fn conflict_offers_the_next_free_version() {
        let mut app = App::new(vec![]);
        app.profiles = vec![
            registry::ProfileRecord {
                id: 1,
                name: "Rust (min)".into(),
            },
            registry::ProfileRecord {
                id: 2,
                name: "Rust (min) v2".into(),
            },
        ];
        app.profile_conflict = Some(ProfileConflict {
            name: "Rust (min)".into(),
            existing: 1,
            seed: ProfileSeed::Generic,
        });
        assert_eq!(app.conflict_version_name(), "Rust (min) v3");
    }

    #[test]
    fn seed_cycles_through_generic_profiles_and_empty() {
        let mut app = App::new(vec![]);
        app.profiles = vec![registry::ProfileRecord {
            id: 7,
            name: "Go (min)".into(),
        }];
        app.profile_seed = ProfileSeed::Generic;
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Profile(7));
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Empty);
        app.cycle_seed(true);
        assert_eq!(app.profile_seed, ProfileSeed::Generic);
        app.cycle_seed(false);
        assert_eq!(app.profile_seed, ProfileSeed::Empty);
    }

    #[test]
    fn sanitizes_ansi_and_progress() {
        assert_eq!(sanitize("\x1b[32mOK\x1b[0m"), "OK");
        assert_eq!(sanitize("pkg  10%\rpkg 100%"), "pkg 100%");
        assert_eq!(sanitize("bell\x07"), "bell");
    }

    #[test]
    fn vim_modes_on_account_screen() {
        let mut app = App::new(vec![]);
        app.step = Step::Account;
        app.vim_mode = true;
        assert_eq!(app.username.mode, Mode::Insert);

        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.username.mode, Mode::Normal);

        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(app.account_field, 1);
        assert_eq!(app.password.mode, Mode::Normal);

        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(app.account_field, 0);

        app.handle_key(key(KeyCode::Char('i')));
        assert_eq!(app.username.mode, Mode::Insert);

        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.account_field, 1);
    }

    #[test]
    fn passwords_are_validated() {
        let mut app = App::new(vec![]);
        app.username = TextInput::new("root");
        assert!(app.credentials_error().is_some());
        app.username = TextInput::new("opencode");
        app.password = TextInput::new("");
        assert!(app.credentials_error().is_some());
        app.password = TextInput::new("secret");
        app.root_password = TextInput::new("secret");
        assert!(app.credentials_error().is_none());
    }

    #[test]
    fn parses_pacman_update_lines() {
        assert_eq!(
            parse_update_names("git 2.45.0-1 -> 2.46.0-1\ncurl 8.7-1 -> 8.8-1\n"),
            vec!["git".to_string(), "curl".to_string()]
        );
        assert!(parse_update_names("").is_empty());
    }

    #[test]
    fn compares_iso_dates() {
        let mut app = App::new(vec![]);
        app.iso_latest_date = Some("2026.12.01".into());
        app.iso_local_date = Some("2026.12.01".into());
        assert!(!app.can_download_iso());
        app.iso_local_date = Some("2026.11.01".into());
        assert!(app.can_download_iso());
        app.iso_local_date = None;
        assert!(app.can_download_iso());
        app.iso_latest_date = None;
        assert!(!app.can_download_iso());
    }

    #[test]
    fn iso_folder_edit_moves_the_iso() {
        let dir = std::env::temp_dir().join(format!("silicon-box-iso-move-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let from = dir.join("from");
        let to = dir.join("to");
        fs::create_dir_all(&from).unwrap();
        fs::write(from.join(generate::ISO_NAME), "iso").unwrap();

        let mut app = App::new(vec![]);
        app.registry = None;
        app.move_iso_between(&from, &to);
        assert!(to.join(generate::ISO_NAME).is_file());
        assert!(!from.join(generate::ISO_NAME).exists());
        assert!(app.notice.unwrap().contains("Moved the Arch ISO"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn iso_removal_prompt_answers() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-iso-prompt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = dir.join("archlinux-x86_64.iso.old-2026.12.22");
        fs::write(&old, "").unwrap();

        let mut app = App::new(vec![]);
        app.registry = None;
        app.step = Step::Done;
        app.iso_removal_prompt = Some(old.clone());

        // n keeps the file and clears the prompt
        app.handle_key(key(KeyCode::Char('n')));
        assert!(old.exists());
        assert!(app.iso_removal_prompt.is_none());
        assert!(
            app.notice
                .as_ref()
                .unwrap()
                .contains("will not be used again")
        );

        // y deletes it
        let old2 = dir.join("archlinux-x86_64.iso.old-2026.12.23");
        fs::write(&old2, "").unwrap();
        app.iso_removal_prompt = Some(old2.clone());
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!old2.exists());
        assert!(app.iso_removal_prompt.is_none());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn import_starts_in_the_vm_folder() {
        let dir = std::env::temp_dir().join(format!("silicon-box-import-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("vm.qcow2"), "disk").unwrap();

        let mut app = App::with_registry(vec![], None);
        app.vm_dir = dir.clone();
        app.vms.clear();
        app.list_index = 0;
        app.open_selected_vm();

        assert_eq!(app.step, Step::ImportPath);
        assert_eq!(app.import_input, format!("{}/", dir.display()));
        assert!(app.completions.iter().any(|c| c.ends_with("vm.qcow2")));

        // a relative name resolves inside the VM folder, not the cwd
        app.import_input = "vm.qcow2".into();
        app.import_vm();
        let err = app.error.unwrap();
        assert!(err.contains(&dir.display().to_string()));

        fs::remove_dir_all(&dir).unwrap();
    }

    fn failed_install(dir: &Path, existed: bool, log: &[&str]) -> App {
        let mut app = App::with_registry(vec![], None);
        app.vm_dir = dir.to_path_buf();
        app.nickname_input = "demo".into();
        app.install_disk_existed = existed;
        let folder = dir.join("demo");
        let _ = fs::create_dir_all(&folder);
        app.generated = Some(vec![folder.join("run-vm.sh")]);
        let (tx, rx) = mpsc::channel();
        tx.send(InstallMsg::Done(Err("boom".into()))).unwrap();
        app.install = Some(InstallState {
            job: Job::Install,
            current: 0,
            log: log.iter().map(|line| line.to_string()).collect(),
            rx,
            result: None,
            pid: Default::default(),
        });
        app.poll_install();
        app
    }

    #[test]
    fn failed_install_removes_the_new_disk_and_writes_the_log() {
        let dir = std::env::temp_dir().join(format!("silicon-box-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let folder = dir.join("demo");
        fs::create_dir_all(&folder).unwrap();
        let disk = folder.join("demo.qcow2");
        fs::write(&disk, "partial").unwrap();
        fs::write(folder.join("run-vm.sh"), "script").unwrap();

        let mut app = failed_install(&dir, false, &[">> creating demo.qcow2", "error: boom"]);

        assert!(!disk.exists());
        assert!(app.install_disk_removed);
        let log = fs::read_to_string(folder.join("demo.log")).unwrap();
        assert!(log.contains(">> creating demo.qcow2"));
        assert!(log.contains("error: boom"));
        assert!(app.confirm_delete_scripts);

        // the same nickname failing again gets the next number
        fs::write(&disk, "partial").unwrap();
        let _ = failed_install(&dir, false, &["second failure"]);
        assert!(folder.join("demo-1.log").is_file());

        // answering the prompt deletes the generated scripts
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!folder.join("run-vm.sh").exists());
        assert!(!app.confirm_delete_scripts);

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn failed_install_keeps_an_older_disk() {
        let dir = std::env::temp_dir().join(format!("silicon-box-keep-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let folder = dir.join("demo");
        fs::create_dir_all(&folder).unwrap();
        let disk = folder.join("demo.qcow2");
        fs::write(&disk, "old image").unwrap();

        let app = failed_install(&dir, true, &["already exists"]);

        assert!(disk.exists());
        assert!(!app.install_disk_removed);
        assert!(folder.join("demo.log").is_file());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn log_name_is_cleaned_up() {
        let mut app = App::with_registry(vec![], None);
        app.nickname_input = " my/vm ".into();
        assert_eq!(app.vm_file_stem(), "my-vm");
        app.nickname_input = "...".into();
        assert_eq!(app.vm_file_stem(), "vm");
        app.nickname_input.clear();
        app.script_name = "run-10GB-A.sh".into();
        assert_eq!(app.vm_file_stem(), "run-10GB-A");
    }

    #[test]
    fn wizard_disk_uses_the_nickname() {
        let mut app = App::with_registry(vec![], None);
        app.nickname_input = "My VM".into();
        assert_eq!(app.wizard_disk_name(), "My-VM.qcow2");
        assert_eq!(app.wizard_vm_dir(), app.vm_dir.join("My-VM"));
        assert_eq!(
            app.wizard_disk_path(),
            app.vm_dir.join("My-VM").join("My-VM.qcow2")
        );
    }

    #[test]
    fn a_file_blocks_the_vm_folder() {
        let dir = std::env::temp_dir().join(format!("silicon-box-block-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut app = App::with_registry(vec![], None);
        app.vm_dir = dir.clone();
        app.nickname_input = "drobo".into();
        // an old launch script already uses the nickname as its file name
        fs::write(dir.join("drobo"), "#!/bin/bash").unwrap();

        assert!(!app.prepare_vm_dir());
        let err = app.error.clone().unwrap();
        assert!(err.contains("is a file, not a folder"));
        assert!(err.contains("drobo v1"));

        // the suggestion skips names that are taken too
        fs::create_dir_all(dir.join("drobo-v1")).unwrap();
        fs::write(dir.join("drobo-v1").join("drobo-v1.qcow2"), "").unwrap();
        assert_eq!(app.versioned_nickname(), "drobo v2");

        // once the file is gone the folder is created
        fs::remove_file(dir.join("drobo")).unwrap();
        assert!(app.prepare_vm_dir());
        assert!(dir.join("drobo").is_dir());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn versioned_nickname_skips_taken_disks() {
        let dir = std::env::temp_dir().join(format!("silicon-box-version-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut app = App::with_registry(vec![], None);
        app.vm_dir = dir.clone();
        app.nickname_input = "foo".into();

        assert_eq!(app.versioned_nickname(), "foo v1");
        fs::create_dir_all(dir.join("foo-v1")).unwrap();
        fs::write(dir.join("foo-v1").join("foo-v1.qcow2"), "").unwrap();
        assert_eq!(app.versioned_nickname(), "foo v2");

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn custom_tools_can_be_added() {
        let mut app = App::with_registry(vec![], None);
        app.step = Step::ToolAdd;

        app.tool_add_input = "bad;name".into();
        app.add_custom_tool();
        assert!(app.tools.is_empty());
        assert_eq!(app.step, Step::ToolAdd);
        assert!(app.error.is_some());

        app.tool_add_input = "my-agent".into();
        app.add_custom_tool();
        assert_eq!(app.tools.len(), 1);
        assert_eq!(app.tools[0].package, "my-agent");
        assert_eq!(app.step, Step::ToolSelect);
        assert_eq!(app.tool_index, 0);

        // duplicates are refused
        app.step = Step::ToolAdd;
        app.tool_add_input = "my-agent".into();
        app.add_custom_tool();
        assert_eq!(app.tools.len(), 1);
    }

    #[test]
    fn tool_check_fills_the_list_when_done() {
        let mut app = App::with_registry(vec![], None);
        let (tx, rx) = mpsc::channel();
        app.tools_rx = Some(rx);
        app.tools_loading = true;

        // nothing yet: the list stays as it is
        app.poll_tools();
        assert!(app.tools_loading);

        tx.send(vec![ToolOption {
            label: "opencode",
            package: "opencode".into(),
            source: packages::Source::Official,
            available: true,
        }])
        .unwrap();
        app.poll_tools();
        assert!(!app.tools_loading);
        assert!(app.tools_checked);
        assert_eq!(app.tools.len(), 1);
        assert_eq!(app.tools[0].label, "opencode");
    }

    #[test]
    fn deleting_a_vm_removes_only_what_was_chosen() {
        let (registry, db) = temp_registry("delete");
        let dir = std::env::temp_dir().join(format!("silicon-box-delete-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let folder = dir.join("demo");
        fs::create_dir_all(&folder).unwrap();
        let disk = folder.join("demo.qcow2");
        fs::write(&disk, "disk").unwrap();
        fs::write(folder.join("install-vm.sh"), "script").unwrap();
        fs::write(folder.join("demo.log"), "log").unwrap();

        let mut app = App::with_registry(vec![], Some(registry));
        app.vm_dir = dir.clone();
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.selected_vm = Some(app.vms[0].id);
        app.found_vm = Some((disk.clone(), 10 << 30));

        // n cancels
        app.delete_files = true;
        app.step = Step::ConfirmDelete;
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.step, Step::DeleteVm);
        assert!(disk.exists());

        // list-only removal keeps the files
        app.delete_files = false;
        app.step = Step::ConfirmDelete;
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.step, Step::List);
        assert!(disk.exists());
        assert!(app.registry.as_ref().unwrap().vms().unwrap().is_empty());

        // files removal takes the whole per-VM folder
        app.registry
            .as_ref()
            .unwrap()
            .add_vm("demo", &disk)
            .unwrap();
        app.refresh_vms();
        app.selected_vm = Some(app.vms[0].id);
        app.found_vm = Some((disk.clone(), 10 << 30));
        app.delete_files = true;
        app.step = Step::ConfirmDelete;
        app.handle_key(key(KeyCode::Char('y')));
        assert!(!folder.exists());
        assert!(app.registry.as_ref().unwrap().vms().unwrap().is_empty());

        fs::remove_dir_all(&dir).unwrap();
        let _ = fs::remove_file(&db);
    }

    #[test]
    fn usb_notice_explains_the_helper_and_host_loss() {
        let notice = usb_notice(Path::new("/vms/drobo"), 2);
        assert!(notice.contains("sudo /vms/drobo/install-usb-rules.sh"));
        assert!(notice.contains("2 device(s)"));
        assert!(notice.contains("host cannot use"));

        let removed = usb_notice(Path::new("/vms/drobo"), 0);
        assert!(removed.contains("--remove"));
    }

    fn usb_device() -> UsbDevice {
        UsbDevice {
            vendor: "045e".into(),
            product: "02c4".into(),
            name: "Kinect".into(),
            bus: "4".into(),
            port: "6".into(),
            speed: "5000".into(),
        }
    }

    #[test]
    fn usb_rule_action_follows_the_selection() {
        // devices selected: always install/update, even when a rule exists
        assert_eq!(usb_rule_action(2, false), Some(UsbRuleAction::Install));
        assert_eq!(usb_rule_action(2, true), Some(UsbRuleAction::Install));
        // last device removed: remove the installed rule
        assert_eq!(usb_rule_action(0, true), Some(UsbRuleAction::Remove));
        // nothing selected and nothing installed: nothing to do
        assert_eq!(usb_rule_action(0, false), None);
    }

    #[test]
    fn sudo_mode_prefers_root_then_cache() {
        assert_eq!(sudo_mode(true, false), SudoMode::Root);
        assert_eq!(sudo_mode(true, true), SudoMode::Root);
        assert_eq!(sudo_mode(false, true), SudoMode::Cached);
        assert_eq!(sudo_mode(false, false), SudoMode::Password);
    }

    #[test]
    fn usb_helper_command_hides_the_sudo_prompt() {
        let helper = Path::new("/vms/drobo/install-usb-rules.sh");
        let (program, args) = usb_helper_command("sudo", helper, SudoMode::Root);
        assert_eq!(program, "/vms/drobo/install-usb-rules.sh");
        assert!(args.is_empty());

        let (program, args) = usb_helper_command("sudo", helper, SudoMode::Cached);
        assert_eq!(program, "sudo");
        assert_eq!(args, ["-n", "/vms/drobo/install-usb-rules.sh"]);

        let (program, args) = usb_helper_command("sudo", helper, SudoMode::Password);
        assert_eq!(program, "sudo");
        assert_eq!(args, ["-S", "-p", "", "/vms/drobo/install-usb-rules.sh"]);
    }

    #[test]
    fn sudo_failure_explains_wrong_passwords() {
        assert!(sudo_failure("Sorry, try again.").contains("Wrong sudo password"));
        assert!(sudo_failure("sudo: a command was not found").contains("a command was not found"));
        assert!(sudo_failure("").contains("sudo failed"));
    }

    #[test]
    fn usb_edit_writes_the_rule_and_opens_the_sudo_prompt() {
        let dir = std::env::temp_dir().join(format!("silicon-box-usb-edit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let mut app = App::with_registry(vec![usb_device()], None);
        app.usb_selected = vec![true];
        app.script_name = "run.sh".into();
        app.found_vm = None; // disk name falls back to vm.qcow2
        app.apply_usb_edit_in(&dir);

        assert!(dir.join(generate::USB_RULES).is_file());
        assert!(dir.join(generate::USB_HELPER).is_file());
        assert_eq!(app.step, Step::UsbSudo);
        let prompt = app.usb_prompt.as_ref().unwrap();
        assert_eq!(prompt.action, UsbRuleAction::Install);
        assert_eq!(prompt.count, 1);
        assert!(prompt.helper.ends_with(generate::USB_HELPER));
        assert_eq!(prompt.link, generate::usb_rule_dest("vm"));

        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn usb_prompt_runs_the_helper_and_drops_the_password() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("silicon-box-usb-sudo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // fake sudo: no cached timestamp; -S reads the password and only runs
        // the helper when it is "secret"
        let sudo = dir.join("sudo");
        fs::write(
            &sudo,
            r#"#!/bin/bash
if [ "$1" = "-n" ]; then exit 1; fi
read -r password
if [ "$password" != "secret" ]; then
    echo "Sorry, try again." >&2
    exit 1
fi
shift 3
exec "$@"
"#,
        )
        .unwrap();
        let helper = dir.join("helper.sh");
        fs::write(&helper, "#!/bin/bash\nexit 0\n").unwrap();
        for path in [&sudo, &helper] {
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }

        let mut prompt = UsbRulePrompt {
            helper: helper.clone(),
            link: dir.join("99-test.rules"),
            count: 2,
            action: UsbRuleAction::Install,
            mode: SudoMode::Password,
            password: TextInput::new("secret"),
            error: None,
            sudo: sudo.display().to_string(),
        };

        let notice = prompt.execute().unwrap();
        assert!(notice.contains("2 USB device(s)"));
        assert!(prompt.password.value.is_empty());

        prompt.password = TextInput::new("wrong");
        let err = prompt.execute().unwrap_err();
        assert!(err.contains("Wrong sudo password"));
        assert!(prompt.password.value.is_empty());

        // the password was dropped: a retry asks for it instead of reusing it
        let err = prompt.execute().unwrap_err();
        assert!(err.contains("Enter your sudo password"));

        fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod core_tests {
    use super::testing::*;
    use super::*;

    #[test]
    fn constructor_loads_the_stored_settings() {
        let mut temp = temp_app("core-settings");
        let registry = temp.app.registry.as_ref().unwrap();
        registry.set_vim_mode(true).unwrap();
        registry.set_setting("banner", "0").unwrap();
        registry
            .set_setting("theme", theme::THEMES[0].name)
            .unwrap();
        registry.set_setting("default_disk", "12").unwrap();
        registry.set_setting("default_ram", "6").unwrap();
        registry.set_setting("default_user", "me").unwrap();
        registry.set_setting("default_password", "pw").unwrap();
        registry.set_setting("default_packages", "git").unwrap();
        registry
            .set_setting("default_extract_dest", "/tmp/extracted-here")
            .unwrap();
        registry.set_setting("stats_mode", "recommended").unwrap();
        registry.set_setting("cache_cleanup_skip", "1").unwrap();
        let profile = registry.add_profile("Rust").unwrap();
        registry
            .set_setting("last_profile", &profile.to_string())
            .unwrap();
        let iso = temp.dir.join("iso-custom");
        registry
            .set_setting("iso_dir", &iso.display().to_string())
            .unwrap();
        let vm_dir = temp.dir.join("vms-custom");
        registry
            .set_setting("vm_dir", &vm_dir.display().to_string())
            .unwrap();

        let app = App::with_registry(vec![], temp.app.registry.take());
        assert!(app.vim_mode);
        assert!(!app.banner);
        assert_eq!(app.theme_index, 0);
        assert_eq!(app.disk_input, "12");
        assert_eq!(app.memory_input, "6");
        assert_eq!(app.username.value, "me");
        assert_eq!(app.password.value, "pw");
        assert_eq!(app.root_password.value, "pw");
        assert_eq!(app.packages_input, "git");
        assert_eq!(app.extract_dest, "/tmp/extracted-here");
        assert_eq!(app.stats_mode, profiles::Variant::Recommended);
        assert!(app.cache_prompt_skip);
        assert_eq!(app.last_profile, Some(profile));
        assert_eq!(app.iso_dir, iso);
        assert_eq!(app.vm_dir, vm_dir);
    }

    #[test]
    fn constructor_without_registry_uses_defaults() {
        let app = App::with_registry(vec![], None);
        assert!(!app.vim_mode);
        assert!(app.banner);
        assert_eq!(app.theme_index, 0);
        assert_eq!(app.disk_input, INITIAL_DISK);
        assert_eq!(app.memory_input, INITIAL_RAM);
        assert_eq!(app.username.value, INITIAL_USER);
        assert!(app.last_profile.is_none());
        assert_eq!(app.iso_dir, generate::default_iso_dir());
        assert_eq!(app.extract_dest, default_extract_dest());
        assert_eq!(app.stats_mode, profiles::Variant::Min);
        assert!(!app.cache_prompt_skip);
    }

    #[test]
    fn constructor_drops_a_stale_last_profile() {
        let mut temp = temp_app("core-stale-profile");
        temp.app
            .registry
            .as_ref()
            .unwrap()
            .set_setting("last_profile", "999")
            .unwrap();
        let app = App::with_registry(vec![], temp.app.registry.take());
        assert!(app.last_profile.is_none());
    }

    #[test]
    fn mouse_clicks_toggle_the_password_eyes() {
        let mut temp = bare_app("core-mouse");
        let app = &mut temp.app;
        // ignored outside the account screen
        app.handle_mouse(1, 1);
        assert!(!app.show_password);

        app.step = Step::Account;
        app.eye_hits = [Some(Rect::new(5, 2, 3, 1)), Some(Rect::new(5, 4, 3, 1))];
        app.handle_mouse(6, 2);
        assert!(app.show_password);
        assert_eq!(app.account_field, 1);
        app.handle_mouse(6, 4);
        assert!(app.show_root_password);
        assert_eq!(app.account_field, 2);
        // a click outside every eye changes nothing
        app.handle_mouse(0, 0);
        assert!(app.show_root_password);
    }

    #[test]
    fn paste_edits_paths_and_replays_keys() {
        let mut temp = bare_app("core-paste");
        let app = &mut temp.app;
        app.step = Step::InjectPaths;
        app.inject_input.clear();
        app.handle_paste("/a\n/b");
        assert_eq!(app.inject_input, "/a, /b, ");

        // an entry already separated is appended without doubling the comma
        app.inject_input = "x, ".into();
        app.handle_paste("/c");
        assert_eq!(app.inject_input, "x, /c, ");

        // a paste of junk changes nothing
        let before = app.inject_input.clone();
        app.handle_paste(" \n ");
        assert_eq!(app.inject_input, before);

        // destination: control characters are dropped
        app.step = Step::InjectDest;
        app.inject_dest.clear();
        app.handle_paste("/ro\tot\n");
        assert_eq!(app.inject_dest, "/root");

        // other screens replay the text as keys
        app.step = Step::Nickname;
        app.nickname_input.clear();
        app.handle_paste("ab\r\n\x01");
        assert_eq!(app.nickname_input, "ab");
        assert_eq!(app.step, Step::Confirm, "the newline pressed Enter");
    }

    #[test]
    fn selections_and_net_mode() {
        let mut temp = bare_app("core-select");
        let app = &mut temp.app;
        app.usb_devices = vec![
            UsbDevice {
                vendor: "1".into(),
                product: "2".into(),
                name: "A".into(),
                bus: "1".into(),
                port: "1".into(),
                speed: "".into(),
            },
            UsbDevice {
                vendor: "3".into(),
                product: "4".into(),
                name: "B".into(),
                bus: "1".into(),
                port: "2".into(),
                speed: "".into(),
            },
        ];
        app.usb_selected = vec![true, false];
        let selected = app.selected_usbs();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].name, "A");
        assert_eq!(app.selected_usb_count(), 1);
        app.net_index = 0;
        assert_eq!(app.net_mode(), NetMode::InternetAndLan);
    }

    #[test]
    fn extract_destination_defaults_to_home() {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        match home {
            Some(home) => assert_eq!(
                default_extract_dest(),
                PathBuf::from(home).display().to_string()
            ),
            None => assert_eq!(default_extract_dest(), "extracted"),
        }
    }

    #[test]
    fn default_folders() {
        let dir = default_vm_dir();
        assert!(dir.ends_with("silicon-box/vms"), "{}", dir.display());
        assert!(cwd().is_absolute());
    }
}
