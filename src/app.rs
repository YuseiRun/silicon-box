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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Start,
    List,
    Settings,
    Updates,
    Defaults,
    DefaultEdit,
    Profiles,
    ProfileSelect,
    ProfileName,
    ProfileConflict,
    Themes,
    VmMenu,
    DeleteVm,
    ConfirmDelete,
    ImportPath,
    RelinkPath,
    ExtractPath,
    ExtractDest,
    InjectPaths,
    InjectDest,
    ExtractCommand,
    DiskSize,
    RamSize,
    Network,
    UsbAsk,
    UsbSelect,
    Account,
    GitAsk,
    GuiAsk,
    EditorAsk,
    ToolSelect,
    ToolAdd,
    Packages,
    CacheAsk,
    FileName,
    Nickname,
    Confirm,
    ExpandSize,
    EditMenu,
    EditUsb,
    /// password prompt for installing/removing the USB udev rule
    UsbSudo,
    EditNet,
    EditMemory,
    EditNickname,
    ConnectScript,
    Installing,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    Vi,
    Vim,
    Neovim,
    None,
}

impl Editor {
    pub const ALL: [Editor; 4] = [Editor::Vi, Editor::Vim, Editor::Neovim, Editor::None];

    pub fn label(self) -> &'static str {
        match self {
            Editor::Vi => "vi",
            Editor::Vim => "vim",
            Editor::Neovim => "neovim",
            Editor::None => "none",
        }
    }

    pub fn package(self) -> Option<&'static str> {
        match self {
            Editor::Vi => Some("vi"),
            Editor::Vim => Some("vim"),
            Editor::Neovim => Some("neovim"),
            Editor::None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetMode {
    InternetAndLan,
    InternetOnly,
    LanOnly,
    None,
}

impl NetMode {
    pub const ALL: [NetMode; 4] = [
        NetMode::InternetAndLan,
        NetMode::InternetOnly,
        NetMode::LanOnly,
        NetMode::None,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NetMode::InternetAndLan => "All (internet + LAN)",
            NetMode::InternetOnly => "Internet only (no LAN)",
            NetMode::LanOnly => "Intranet only (LAN, no internet)",
            NetMode::None => "None (no network)",
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            NetMode::InternetAndLan => "All",
            NetMode::InternetOnly => "Internet",
            NetMode::LanOnly => "Intranet",
            NetMode::None => "None",
        }
    }

    pub fn needs_network(self) -> bool {
        self != NetMode::None
    }

    /// Stable key used in `vm.conf`.
    pub fn key(self) -> &'static str {
        match self {
            NetMode::InternetAndLan => "all",
            NetMode::InternetOnly => "internet",
            NetMode::LanOnly => "intranet",
            NetMode::None => "none",
        }
    }

    pub fn from_key(key: &str) -> Option<NetMode> {
        Self::ALL.iter().copied().find(|mode| mode.key() == key)
    }

    /// Single letter used in launch script names.
    pub fn letter(self) -> char {
        match self {
            NetMode::InternetAndLan => 'A',
            NetMode::InternetOnly => 'I',
            NetMode::LanOnly => 'L',
            NetMode::None => 'N',
        }
    }
}

/// What the udev rule for a VM's USB devices needs: (re)install or remove.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbRuleAction {
    Install,
    Remove,
}

/// How the helper is started: directly as root, via cached sudo, or with a
/// password typed into the prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SudoMode {
    Root,
    Cached,
    Password,
}

/// The USB udev rule waiting for the sudo answer.
#[derive(Clone, Debug)]
pub struct UsbRulePrompt {
    pub helper: PathBuf,
    /// /etc/udev/rules.d/99-silicon-box-<nickname>.rules
    pub link: PathBuf,
    pub count: usize,
    pub action: UsbRuleAction,
    pub mode: SudoMode,
    /// masked sudo password, cleared after every attempt
    pub password: TextInput,
    pub error: Option<String>,
    /// escalation program ("sudo"; tests point it at a fake script)
    pub sudo: String,
}

#[derive(Clone, Debug)]
pub struct InjectItem {
    pub path: String,
    pub is_dir: bool,
    pub exists: bool,
}

pub const ACCOUNT_FIELDS: [&str; 4] = ["Username", "Password", "Root password", "Auto login"];

/// Keys and labels of the defaults stored in the registry settings table.
pub const DEFAULT_KEYS: [(&str, &str); 9] = [
    ("default_disk", "Disk size (GiB)"),
    ("default_ram", "RAM (GiB)"),
    ("default_tool", "AI tool package"),
    ("default_user", "Username"),
    ("default_password", "Password"),
    ("default_packages", "Extra packages"),
    ("vm_dir", "VM folder"),
    ("extract_cmd_global", "Extract command"),
    ("iso_dir", "ISO folder"),
];

/// Initial values used when nothing is stored in the registry.
pub const INITIAL_DISK: &str = "10";
pub const INITIAL_RAM: &str = "4";
pub const INITIAL_USER: &str = "sibox";
pub const INITIAL_PASSWORD: &str = "";

/// Entries in the Settings menu (see `draw_settings`).
pub const SETTINGS_ITEMS: usize = 8;

/// Built-in extract command; `$SRC`, `$OUT`, `$IMAGE_NAME` and
/// `$EXTRACT_PATH` are exported in the appliance.
pub const DEFAULT_EXTRACT_COMMAND: &str = r#"cp -a "$SRC" "$OUT"/"#;

/// AI coding CLI options, checked against pacman/AUR in the background.
pub const TOOL_CANDIDATES: [(&str, &str); 11] = [
    ("opencode", "opencode"),
    ("Claude Code", "claude-code"),
    ("Kilo CLI", "kilo-cli"),
    ("Aider", "aider-chat"),
    ("Cline", "cline"),
    ("Goose", "goose-cli"),
    ("Crush", "crush-bin"),
    ("Pi", "pi"),
    ("Codex CLI", "codex-cli"),
    ("Gemini/Antigravity CLI", "gemini-cli"),
    ("Odysseus", "odysseus-ai"),
];

#[derive(Clone, Debug)]
pub struct ToolOption {
    pub label: &'static str,
    pub package: String,
    pub source: packages::Source,
    /// found in the official repos or the AUR
    pub available: bool,
}

/// Where a new profile copies its values from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileSeed {
    Generic,
    Profile(i64),
    Empty,
}

/// Pending "that name already exists" answer for a new profile.
#[derive(Clone, Debug)]
pub struct ProfileConflict {
    pub name: String,
    pub existing: i64,
    pub seed: ProfileSeed,
}

/// What to do with a requested VM disk size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiskVerdict {
    Ok,
    /// fits, but above the recommended half of the free space: ask first
    Tight,
    /// does not fit on this machine at all
    TooLarge,
}

/// Highest disk size recommended for the free space: half of it,
/// keeping 1 GiB for the host.
pub fn recommended_disk_gib(available: u64) -> u64 {
    available.saturating_sub(1) / 2
}

/// Judge a disk size against the free space. A VM is never allowed to
/// take more than what is free; above half (minus 1 GiB) it is only a
/// warning because the user may know what they are doing.
pub fn disk_guard(available: u64, requested: u64) -> DiskVerdict {
    if requested > available {
        DiskVerdict::TooLarge
    } else if requested.saturating_mul(2) > available.saturating_sub(1) {
        DiskVerdict::Tight
    } else {
        DiskVerdict::Ok
    }
}

/// Install stages, in order; the installer output is mapped onto these.
pub const STAGES: [&str; 8] = [
    "Creating the disk image",
    "Preparing the Arch ISO",
    "Booting the installer",
    "Partitioning the disk",
    "Installing the base system",
    "Configuring the system",
    "Installing opencode",
    "Finishing up",
];

/// Expand stages, in order; mapped from the expand script output.
pub const EXPAND_STAGES: [&str; 6] = [
    "Growing the disk image",
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Resizing the partition",
    "Growing the filesystem",
    "Finishing up",
];

/// Connectivity-edit stages, in order.
pub const EDIT_NET_STAGES: [&str; 4] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Updating the firewall",
    "Finishing up",
];

/// Extract stages, in order.
pub const EXTRACT_STAGES: [&str; 5] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Mounting the disk",
    "Copying files",
    "Finishing up",
];

/// ISO update stages, in order.
pub const UPDATE_STAGES: [&str; 3] = [
    "Downloading the new Arch ISO",
    "Swapping in the new ISO",
    "Finishing up",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Job {
    Install,
    Expand,
    EditNet,
    Extract,
    Inject,
    UpdateIso,
}

impl Job {
    pub fn script(self) -> &'static str {
        match self {
            Job::Install => "install-vm.sh",
            Job::Expand => "expand-vm.sh",
            Job::EditNet => "edit-net-vm.sh",
            Job::Extract => "extract-vm.sh",
            Job::Inject => "inject-vm.sh",
            Job::UpdateIso => "update-iso.sh",
        }
    }

    pub fn stages(self) -> &'static [&'static str] {
        match self {
            Job::Install => &STAGES,
            Job::Expand => &EXPAND_STAGES,
            Job::EditNet => &EDIT_NET_STAGES,
            Job::Extract | Job::Inject => &EXTRACT_STAGES,
            Job::UpdateIso => &UPDATE_STAGES,
        }
    }

    pub fn success_title(self) -> &'static str {
        match self {
            Job::Install => "VM created successfully!",
            Job::Expand => "VM expanded successfully!",
            Job::EditNet => "Connectivity updated!",
            Job::Extract => "Files extracted!",
            Job::Inject => "Files injected!",
            Job::UpdateIso => "Arch ISO updated!",
        }
    }
}

pub enum InstallMsg {
    Line(String),
    Done(Result<(), String>),
}

pub struct InstallState {
    pub job: Job,
    pub current: usize,
    pub log: Vec<String>,
    pub rx: Receiver<InstallMsg>,
    pub result: Option<Result<(), String>>,
}

impl InstallState {
    /// Spawn the job's script in `dir` and stream its output back.
    pub fn start(dir: &Path, job: Job) -> Self {
        let (tx, rx) = mpsc::channel();
        let dir = dir.to_path_buf();

        thread::spawn(move || {
            let child = Command::new("bash")
                .arg("-c")
                .arg(format!("exec bash {} 2>&1", job.script()))
                .current_dir(&dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();

            let mut child = match child {
                Ok(child) => child,
                Err(err) => {
                    let _ = tx.send(InstallMsg::Done(Err(err.to_string())));
                    return;
                }
            };

            let stdout = child.stdout.take().expect("piped stdout");
            let line_tx = tx.clone();
            let reader = thread::spawn(move || {
                use std::io::BufRead;
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines().map_while(Result::ok) {
                    let _ = line_tx.send(InstallMsg::Line(line));
                }
            });

            let status = child.wait();
            let _ = reader.join();

            let result = match status {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(format!("installer exited with {status}")),
                Err(err) => Err(err.to_string()),
            };
            let _ = tx.send(InstallMsg::Done(result));
        });

        Self {
            job,
            current: 0,
            log: Vec::new(),
            rx,
            result: None,
        }
    }
}

/// Map one line of a job's output onto a stage index.
pub fn stage_for_line(job: Job, line: &str) -> Option<usize> {
    let line = line.to_ascii_lowercase();
    let stage = match job {
        Job::Install => {
            if line.contains(">> creating") {
                0
            } else if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                1
            } else if line.contains(">> booting the installer") {
                2
            } else if line.contains("### [guest] partition") {
                3
            } else if line.contains("### [guest] pacstrap") {
                4
            } else if line.contains("### [guest] target setup") {
                5
            } else if line.contains("### [target] opencode") {
                6
            } else {
                return None;
            }
        }
        Job::Expand => {
            if line.contains(">> growing") {
                0
            } else if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                1
            } else if line.contains(">> booting the appliance") {
                2
            } else if line.contains("### [guest] partition") {
                3
            } else if line.contains("### [guest] filesystem") {
                4
            } else {
                return None;
            }
        }
        Job::EditNet => {
            if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                0
            } else if line.contains(">> booting the appliance") {
                1
            } else if line.contains("### [guest] firewall") {
                2
            } else {
                return None;
            }
        }
        Job::Extract | Job::Inject => {
            if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                0
            } else if line.contains(">> booting the appliance") {
                1
            } else if line.contains("### [guest] mount") {
                2
            } else if line.contains("### [guest] copy") {
                3
            } else {
                return None;
            }
        }
        Job::UpdateIso => {
            if line.contains(">> downloading") {
                0
            } else if line.contains(">> swapping") {
                1
            } else {
                return None;
            }
        }
    };
    Some(stage)
}

/// Strip ANSI escapes, carriage-return rewrites and control characters;
/// clamp the length so a runaway progress line cannot flood the log.
pub fn sanitize(line: &str) -> String {
    // pacman rewrites the same line with \r; keep only the final state
    let line = line.rsplit('\r').next().unwrap_or(line);

    let mut out = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x1b' => match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\r' | '\n' => {}
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    if out.chars().count() > 300 {
        out = out.chars().take(300).collect();
    }
    out
}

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
    pub vms: Vec<registry::VmRecord>,
    pub registry: Option<registry::Registry>,
    pub import_input: String,
    pub relink_input: String,
    pub vm_dir: PathBuf,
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
    /// git was requested for the VM
    pub git: bool,
    /// import the host's global git config
    pub git_import_config: bool,
    /// the "import your config?" question is showing
    pub git_config_prompt: bool,
    /// the host's global git config, ready to be written into the VM
    pub git_config: Option<String>,
    /// the config could not be read: warn instead of failing
    pub git_config_warning: Option<String>,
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
    pub quit: bool,
}

impl App {
    pub fn new(usb_devices: Vec<UsbDevice>) -> Self {
        Self::with_registry(usb_devices, registry::Registry::open().ok())
    }

    /// Build an app around a given registry (a temp database in tests).
    fn with_registry(usb_devices: Vec<UsbDevice>, registry: Option<registry::Registry>) -> Self {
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
            vms,
            registry,
            import_input: String::new(),
            relink_input: String::new(),
            vm_dir,
            iso_dir,
            pacman_updates: Vec::new(),
            pacman_updates_error: None,
            iso_local_date: None,
            iso_latest_date: None,
            iso_check_error: None,
            iso_removal_prompt: None,
            pending_iso_old: None,
            extract_path: "/home".to_string(),
            extract_dest: "extracted".to_string(),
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
            git: false,
            git_import_config: false,
            git_config_prompt: false,
            git_config: None,
            git_config_warning: None,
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
            quit: false,
        }
    }

    pub fn net_mode(&self) -> NetMode {
        NetMode::ALL[self.net_index]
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
                            state.log.push(line);
                            // the VM creation log is kept whole: it is
                            // written to a file when the install fails
                            if state.job != Job::Install && state.log.len() > 2000 {
                                state.log.remove(0);
                            }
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
                // stay in the app so the path can be changed and retried
                self.extract_tail = self
                    .install
                    .as_ref()
                    .map(|state| state.log.iter().rev().take(6).rev().cloned().collect())
                    .unwrap_or_default();
                self.reload_extractions();
                self.extract_index = 0;
                self.extract_input_focus = true;
                self.error = Some(format!(
                    "Could not extract at {}. Ask AI to extract it - this application cannot do it at this point.",
                    self.extract_path
                ));
                self.step = Step::ExtractPath;
                return;
            }
            if finished_job == Some(Job::Install) && !success {
                self.cleanup_failed_install();
            }
            self.step = Step::Done;
            if success {
                match finished_job {
                    Some(Job::Expand) => self.found_vm = disk::find_vm(&cwd()),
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

    /// After a failed VM creation: drop the half-written disk (unless an
    /// older image was already there) and keep the whole installer log next
    /// to the VM as NICKNAME.log (NICKNAME-1.log, ... when the name is taken).
    fn cleanup_failed_install(&mut self) {
        self.install_disk_removed = false;
        if !self.install_disk_existed {
            self.install_disk_removed = std::fs::remove_file(self.wizard_disk_path()).is_ok();
        }
        let log = self
            .install
            .as_ref()
            .map(|state| {
                let mut text = state.log.join("\n");
                if let Some(Err(err)) = &state.result {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&format!("error: {err}"));
                }
                text
            })
            .unwrap_or_default();
        let path = unique_log_path(&self.wizard_vm_dir(), &self.vm_file_stem());
        if std::fs::write(&path, format!("{log}\n")).is_ok() {
            self.install_log_saved = Some(path);
        }
        self.confirm_delete_scripts = self
            .generated
            .as_ref()
            .is_some_and(|files| !files.is_empty());
    }

    /// Nickname of the VM being created, cleaned up for use in a file name.
    fn vm_file_stem(&self) -> String {
        sanitize_stem(&self.vm_nickname())
    }

    /// Nickname of the VM being created (or the script name when it is empty).
    fn vm_nickname(&self) -> String {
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

    fn wizard_disk_path(&self) -> PathBuf {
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
    fn prepare_vm_dir(&mut self) -> bool {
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
    fn versioned_nickname(&self) -> String {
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
    fn delete_generated_scripts(&mut self) {
        if let Some(files) = self.generated.take() {
            for file in files {
                let _ = std::fs::remove_file(file);
            }
            self.notice = Some("Scripts deleted.".into());
        }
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

    fn credentials_error(&self) -> Option<(usize, String)> {
        let name = &self.username.value;
        let valid_name = !name.is_empty()
            && name != "root"
            && !name.starts_with('-')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !valid_name {
            return Some((
                0,
                "Username: letters, digits, _ or - only (and not root).".into(),
            ));
        }
        if self.password.value.is_empty() {
            return Some((1, "User password cannot be empty.".into()));
        }
        if self.root_password.value.is_empty() {
            return Some((2, "Root password cannot be empty.".into()));
        }
        None
    }

    fn account_input(&self) -> Option<&TextInput> {
        match self.account_field {
            0 => Some(&self.username),
            1 => Some(&self.password),
            2 => Some(&self.root_password),
            _ => None,
        }
    }

    fn account_input_mut(&mut self) -> Option<&mut TextInput> {
        match self.account_field {
            0 => Some(&mut self.username),
            1 => Some(&mut self.password),
            2 => Some(&mut self.root_password),
            _ => None,
        }
    }

    /// Mode shown in the footer while in vim mode.
    pub fn current_mode(&self) -> Mode {
        match self.step {
            Step::Account => self
                .account_input()
                .map(|input| input.mode)
                .unwrap_or(Mode::Normal),
            Step::DiskSize
            | Step::RamSize
            | Step::ExpandSize
            | Step::Packages
            | Step::FileName
            | Step::ProfileName
            | Step::ImportPath
            | Step::ExtractPath
            | Step::ExtractDest
            | Step::UsbSudo => Mode::Insert,
            _ => Mode::Normal,
        }
    }

    fn write_scripts(&self, out: &Path) -> Result<Vec<PathBuf>, String> {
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
            clean_cache: self.clean_cache,
        };
        let selected = self.selected_usbs();
        generate::generate(&options, &selected, out)
            .map_err(|err| format!("failed to write scripts: {err}"))
    }

    /// Boot the selected VM with its launch script.
    fn boot_selected(&mut self) {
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

    /// Called by the main loop after the VM process exits.
    pub fn set_run_finished(&mut self, status: std::io::Result<std::process::ExitStatus>) {
        match status {
            Ok(status) if status.success() => self.error = None,
            Ok(status) => self.error = Some(format!("VM exited with {status}")),
            Err(err) => self.error = Some(format!("failed to run the VM: {err}")),
        }
        self.refresh_vms();
    }

    fn refresh_vms(&mut self) {
        self.vms = self
            .registry
            .as_ref()
            .and_then(|registry| registry.vms().ok())
            .unwrap_or_default();
        let total = self.vms.len() + 1;
        if self.list_index >= total {
            self.list_index = total - 1;
        }
    }

    fn open_selected_vm(&mut self) {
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
                self.step = Step::VmMenu;
            } else {
                self.confirm_remove = Some(record.id);
            }
        } else {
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
        }
    }

    /// Remove the VM opened from the list, and its files when asked to.
    fn delete_selected_vm(&mut self) {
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
                    let here = cwd();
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
    fn remove_vm_logs(&self, folder: &Path, disk: &Path) {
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

    /// Value of a default key for the running New VM wizard.
    fn profile_value(&self, key: &str) -> Option<String> {
        let registry = self.registry.as_ref()?;
        match self.wizard_profile {
            Some(id) => registry.profile_setting(id, key),
            None => registry.setting(key),
        }
    }

    /// Re-fill the wizard fields from the profile chosen for this VM.
    fn apply_profile_to_wizard(&mut self) {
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
        self.cap_disk_to_free_space();
    }

    fn refresh_free_disk(&mut self) {
        self.free_disk_gib = host::free_disk_gib(&self.vm_dir);
    }

    /// Keep the suggested disk size under half of the free space.
    fn cap_disk_to_free_space(&mut self) {
        let Some(available) = self.free_disk_gib else {
            return;
        };
        if let Ok(gib) = self.disk_input.parse::<u64>() {
            if disk_guard(available, gib) != DiskVerdict::Ok {
                self.disk_input = recommended_disk_gib(available).to_string();
            }
        }
    }

    /// Disk and RAM the wizard starts with: the chosen profile's values,
    /// swapped to the min/recommended variant picked in Settings when the
    /// profile is a language preset. A recommended value is never above
    /// half the host RAM; a min above it is kept (it is the requirement)
    /// and confirmed on the RAM screen.
    fn wizard_stats(&self) -> (String, String) {
        let mut disk = self
            .profile_value("default_disk")
            .unwrap_or_else(|| INITIAL_DISK.to_string());
        let mut ram = self
            .profile_value("default_ram")
            .unwrap_or_else(|| INITIAL_RAM.to_string());
        if let Some((language, variant)) = self
            .wizard_profile
            .and_then(|id| self.profile_name(id))
            .and_then(|name| profiles::preset_variant(&name))
        {
            if variant != self.stats_mode {
                if let Some((other_disk, other_ram)) =
                    self.counterpart_stats(language, self.stats_mode)
                {
                    disk = other_disk;
                    ram = other_ram;
                }
            }
        }
        if self.stats_mode == profiles::Variant::Recommended {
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

    /// Disk/RAM saved in the counterpart preset profile, falling back to
    /// the built-in table.
    fn counterpart_stats(
        &self,
        language: &str,
        variant: profiles::Variant,
    ) -> Option<(String, String)> {
        let preset = profiles::preset_stats(language, variant)?;
        let saved = self
            .profiles
            .iter()
            .find(|profile| {
                profile
                    .name
                    .eq_ignore_ascii_case(&profiles::preset_name(language, variant))
            })
            .and_then(|profile| {
                let registry = self.registry.as_ref()?;
                Some((
                    registry.profile_setting(profile.id, "default_disk"),
                    registry.profile_setting(profile.id, "default_ram"),
                ))
            });
        let (saved_disk, saved_ram) = saved.unwrap_or((None, None));
        Some((
            saved_disk.unwrap_or_else(|| preset.disk.to_string()),
            saved_ram.unwrap_or_else(|| preset.ram.to_string()),
        ))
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

    fn ram_too_large_message(&self, gib: u64) -> String {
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

    fn reset_defaults(&mut self) {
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

    fn store_default(&self, index: usize, value: &str) {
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

    fn refresh_profiles(&mut self) {
        self.profiles = self
            .registry
            .as_ref()
            .and_then(|registry| registry.profiles().ok())
            .unwrap_or_default();
        let menu_len = self.profiles_menu_len();
        if self.profile_index >= menu_len {
            self.profile_index = menu_len - 1;
        }
        if self.profile_select_index >= self.profiles.len() + 1 {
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

    /// Generic Default, every profile, then New profile, Restore presets and Back.
    fn profiles_menu_len(&self) -> usize {
        self.profiles.len() + 4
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

    fn restore_presets(&mut self) {
        if let Some(registry) = &self.registry {
            let added = restore_presets(registry);
            self.notice = Some(format!("{added} language preset(s) restored."));
        }
        self.refresh_profiles();
    }

    /// Copy a seed into a profile, replacing its stored values.
    fn seed_profile(&self, id: i64, seed: ProfileSeed) {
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

    fn create_profile(&mut self, name: &str, seed: ProfileSeed) {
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

    fn start_new_vm(&mut self) {
        self.error = None;
        self.refresh_free_disk();
        if self.profiles.is_empty() {
            self.wizard_profile = None;
            self.apply_profile_to_wizard();
            self.start_tools_check();
            self.step = Step::DiskSize;
            return;
        }
        self.profile_select_index = self
            .last_profile
            .and_then(|id| self.profiles.iter().position(|profile| profile.id == id))
            .map(|index| index + 1)
            .unwrap_or(0);
        self.step = Step::ProfileSelect;
    }

    fn choose_profile(&mut self, index: usize) {
        self.wizard_profile = if index == 0 {
            None
        } else {
            self.profiles.get(index - 1).map(|profile| profile.id)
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

    fn open_profile_defaults(&mut self, index: usize) {
        self.defaults_profile = if index == 0 {
            None
        } else {
            self.profiles.get(index - 1).map(|profile| profile.id)
        };
        self.defaults_index = 0;
        self.error = None;
        self.notice = None;
        self.step = Step::Defaults;
    }

    fn seed_options(&self) -> Vec<ProfileSeed> {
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

    fn cycle_seed(&mut self, forward: bool) {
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

    fn submit_profile_name(&mut self) {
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

    fn resolve_profile_conflict(&mut self, overwrite: bool) {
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

    /// The ISO the appliance scripts would use (ISO folder first).
    fn local_iso(&self) -> Option<PathBuf> {
        [
            self.iso_dir.join(generate::ISO_NAME),
            cwd().join(generate::ISO_NAME),
        ]
        .into_iter()
        .find(|path| path.is_file())
    }

    /// Move the ISO when its folder setting is saved.
    fn move_iso_between(&mut self, from: &Path, to: &Path) {
        if from == to {
            return;
        }
        match generate::move_iso(from, to) {
            Ok(Some(path)) => {
                self.notice = Some(format!("Moved the Arch ISO to {}.", path.display()));
                self.error = None;
            }
            Ok(None) => {}
            Err(err) => {
                self.error = Some(format!("Could not move the Arch ISO: {err}"));
                self.notice = None;
            }
        }
    }

    /// Run the package and ISO checks shown on the Updates screen.
    fn refresh_updates(&mut self) {
        match check_pacman_updates() {
            Ok(names) => {
                self.pacman_updates = names;
                self.pacman_updates_error = None;
            }
            Err(err) => {
                self.pacman_updates.clear();
                self.pacman_updates_error = Some(err);
            }
        }

        self.iso_local_date = self
            .local_iso()
            .and_then(|path| generate::iso_build_date(&path));
        match fetch_latest_iso_date() {
            Ok(date) => {
                self.iso_latest_date = Some(date);
                self.iso_check_error = None;
            }
            Err(err) => {
                self.iso_latest_date = None;
                self.iso_check_error = Some(err);
            }
        }
    }

    pub fn can_download_iso(&self) -> bool {
        match &self.iso_latest_date {
            Some(latest) => match &self.iso_local_date {
                Some(local) => latest > local,
                None => true,
            },
            None => false,
        }
    }

    /// y on the removal prompt: delete the old ISO.
    fn remove_old_iso(&mut self, old: &Path) {
        let result = if old.exists() {
            fs::remove_file(old)
        } else {
            Ok(())
        };
        match result {
            Ok(()) => {
                if let Some(registry) = &self.registry {
                    let _ = registry.set_iso_old(None);
                }
                self.iso_removal_prompt = None;
                self.notice = Some(format!("Removed the old ISO {}.", old.display()));
                self.error = None;
            }
            Err(err) => {
                self.error = Some(format!("Could not remove {}: {err}", old.display()));
            }
        }
    }

    /// n on the removal prompt: keep the file, but never use it again.
    fn keep_old_iso(&mut self, old: &Path) {
        if let Some(registry) = &self.registry {
            let _ = registry.set_iso_old(None);
        }
        self.iso_removal_prompt = None;
        self.notice = Some(format!(
            "Kept {}. It will not be used again - delete it manually when you no longer need it.",
            old.display()
        ));
        self.error = None;
    }

    /// Start the swap job: download as .new, then rename the old ISO.
    fn start_iso_update(&mut self) {
        if !self.can_download_iso() {
            self.notice = Some(if self.iso_latest_date.is_none() {
                "Could not determine the newest Arch ISO - press r to check again.".into()
            } else {
                "The Arch ISO is already up to date.".into()
            });
            return;
        }
        let target = self.iso_dir.join(generate::ISO_NAME);
        if let Some(found) = self.local_iso() {
            if found != target {
                let from = found.parent().map(Path::to_path_buf).unwrap_or_else(cwd);
                if let Err(err) = generate::move_iso(&from, &self.iso_dir) {
                    self.error = Some(format!("Could not move the Arch ISO: {err}"));
                    return;
                }
            }
        }
        let old = generate::old_iso_path(&self.iso_dir, &generate::today_stamp());
        match generate::generate_update_iso(&self.iso_dir, &old) {
            Ok(_) => {
                self.pending_iso_old = Some(old);
                self.error = None;
                self.notice = None;
                self.install = Some(InstallState::start(&self.iso_dir, Job::UpdateIso));
                self.step = Step::Installing;
            }
            Err(err) => self.error = Some(format!("failed to write the update script: {err}")),
        }
    }

    fn refresh_completions(&mut self) {
        let input = match self.step {
            Step::ImportPath => self.import_input.clone(),
            Step::ExtractDest => self.extract_dest.clone(),
            Step::InjectPaths => self.inject_completion_input(),
            _ => {
                self.completions.clear();
                return;
            }
        };
        // imports start in the VM folder, the other pickers in the cwd
        let base = match self.step {
            Step::ImportPath => self.vm_dir.clone(),
            _ => cwd(),
        };
        self.completions = host_completions(&input, &base);
        self.completion_index = 0;
    }

    /// What completion applies to in the inject input: the segment after the
    /// last comma, or the current directory while that segment is empty.
    fn inject_completion_input(&self) -> String {
        let segment = self
            .inject_input
            .rsplit(',')
            .next()
            .unwrap_or("")
            .trim_start();
        if !segment.is_empty() {
            return segment.to_string();
        }
        let mut dir = cwd().display().to_string();
        if !dir.ends_with('/') {
            dir.push('/');
        }
        dir
    }

    /// Split the inject input into the part before the last comma (comma
    /// included) and the segment being typed.
    fn inject_split(&self) -> (String, String) {
        match self.inject_input.rfind(',') {
            Some(index) => (
                self.inject_input[..=index].to_string(),
                self.inject_input[index + 1..].to_string(),
            ),
            None => (String::new(), self.inject_input.clone()),
        }
    }

    fn accept_completion(&mut self) {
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

    fn import_vm(&mut self) {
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

    fn toggle_banner(&mut self) {
        self.banner = !self.banner;
        if let Some(registry) = &self.registry {
            let _ = registry.set_setting("banner", if self.banner { "1" } else { "0" });
        }
    }

    fn toggle_stats_mode(&mut self) {
        self.stats_mode = self.stats_mode.toggled();
        if let Some(registry) = &self.registry {
            let _ = registry.set_setting("stats_mode", self.stats_mode.label());
        }
    }

    fn toggle_cache_prompt(&mut self) {
        self.cache_prompt_skip = !self.cache_prompt_skip;
        if let Some(registry) = &self.registry {
            if self.cache_prompt_skip {
                let _ = registry.set_setting("cache_cleanup_skip", "1");
            } else {
                let _ = registry.remove_setting("cache_cleanup_skip");
            }
        }
    }

    fn toggle_vim_mode(&mut self) {
        self.vim_mode = !self.vim_mode;
        if let Some(registry) = &self.registry {
            let _ = registry.set_vim_mode(self.vim_mode);
        }
    }

    fn reload_extractions(&mut self) {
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

    fn load_extract_command(&mut self) {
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

    fn extract_dest_path(&self) -> PathBuf {
        let raw = self.extract_dest.trim();
        if raw.is_empty() {
            cwd().join("extracted")
        } else if Path::new(raw).is_absolute() {
            PathBuf::from(raw)
        } else {
            cwd().join(raw)
        }
    }

    /// Enter on the destination screen: warn first if something would be
    /// overwritten, otherwise start.
    fn request_extract(&mut self) {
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

    fn start_inject(&mut self) {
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
        let out = cwd();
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

    fn start_extract(&mut self) {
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
        let out = cwd();
        self.extract_tail.clear();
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

    fn apply_memory_edit(&mut self) {
        let out = cwd();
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

    /// Start the pacman/AUR check for the tool list once, in the background.
    fn start_tools_check(&mut self) {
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

    fn pick_default_tool(&mut self) {
        let default_tool = self.profile_value("default_tool");
        self.tool_index = default_tool
            .and_then(|name| self.tools.iter().position(|tool| tool.package == name))
            .or_else(|| self.tools.iter().position(|tool| tool.label == "opencode"))
            .unwrap_or(0);
    }

    fn enter_tool_select(&mut self) {
        self.start_tools_check();
        self.step = Step::ToolSelect;
    }

    /// Add the package typed on the ToolAdd screen to the tool list.
    fn add_custom_tool(&mut self) {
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

    fn enter_filename_step(&mut self) {
        let size = self.disk_gib.unwrap_or(10);
        let base = generate::default_script_name(size, self.net_mode());
        self.default_script = generate::unique_script_name(&self.vm_dir, &base);
        self.script_name.clear();
        self.error = None;
        self.step = Step::FileName;
    }

    fn vm_disk_name(&self) -> String {
        self.found_vm
            .as_ref()
            .and_then(|(path, _)| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| generate::DISK.to_string())
    }

    /// Seed USB/network selections from the VM's existing launch script.
    fn load_run_config(&mut self) {
        let config = generate::read_run_config(&cwd());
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
            generate::unique_script_name(&cwd(), &base)
        });
    }

    fn apply_usb_edit(&mut self) {
        let out = cwd();
        self.apply_usb_edit_in(&out);
    }

    /// Save the USB selection into the launch script and the udev rule, then
    /// ask for sudo (or finish with a notice when there is nothing to do).
    fn apply_usb_edit_in(&mut self, out: &Path) {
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
    fn ask_usb_rule(&mut self, out: &Path, nickname: &str, count: usize) {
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

    fn handle_usb_sudo_key(&mut self, key: KeyEvent) {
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

    fn run_usb_prompt(&mut self) {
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

    fn apply_net_edit(&mut self) {
        let out = cwd();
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

    pub fn handle_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        match self.step {
            Step::Start => match code {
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
            },

            Step::List => {
                let total = self.vms.len() + 1;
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

            Step::Settings => match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.settings_index =
                        (self.settings_index + SETTINGS_ITEMS - 1) % SETTINGS_ITEMS;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.settings_index = (self.settings_index + 1) % SETTINGS_ITEMS;
                }
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Char('l') => {
                    match self.settings_index {
                        0 => {
                            self.refresh_profiles();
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
                        4 => {
                            self.theme_saved = self.theme_index;
                            self.step = Step::Themes;
                        }
                        5 => self.toggle_vim_mode(),
                        6 => self.toggle_banner(),
                        _ => self.step = Step::Start,
                    }
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
                _ => {}
            },

            Step::Updates => match code {
                KeyCode::Char('d') | KeyCode::Char('D') => self.start_iso_update(),
                KeyCode::Char('r') | KeyCode::Char('R') => {
                    self.error = None;
                    self.notice = None;
                    self.refresh_updates();
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Settings,
                _ => {}
            },

            Step::Themes => match code {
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
            },

            Step::Defaults => match code {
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
            },

            Step::DefaultEdit => match code {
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
            },

            Step::Profiles => {
                let menu_len = self.profiles_menu_len();
                let new_index = self.profiles.len() + 1;
                let restore_index = self.profiles.len() + 2;
                match code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.profile_index = (self.profile_index + menu_len - 1) % menu_len;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.profile_index = (self.profile_index + 1) % menu_len;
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
                    KeyCode::Char('d') | KeyCode::Char('D') if self.profile_index > 0 => {
                        if let Some(profile) = self.profiles.get(self.profile_index - 1) {
                            self.confirm_profile_remove = Some(profile.id);
                        }
                    }
                    KeyCode::Char('n') | KeyCode::Char('N')
                        if self.confirm_profile_remove.is_none() =>
                    {
                        self.profile_name_input.clear();
                        self.profile_seed = if self.profile_index == 0 {
                            ProfileSeed::Generic
                        } else {
                            self.profiles
                                .get(self.profile_index - 1)
                                .map(|profile| ProfileSeed::Profile(profile.id))
                                .unwrap_or(ProfileSeed::Generic)
                        };
                        self.error = None;
                        self.step = Step::ProfileName;
                    }
                    KeyCode::Enter | KeyCode::Char('l') => {
                        if self.profile_index == 0 || self.profile_index <= self.profiles.len() {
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

            Step::ProfileSelect => {
                let total = self.profiles.len() + 1;
                match code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.profile_select_index = (self.profile_select_index + total - 1) % total;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.profile_select_index = (self.profile_select_index + 1) % total;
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

            Step::ProfileName => match code {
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
            },

            Step::ProfileConflict => match code {
                KeyCode::Char('o') | KeyCode::Char('O') => self.resolve_profile_conflict(true),
                KeyCode::Char('v') | KeyCode::Char('V') => self.resolve_profile_conflict(false),
                KeyCode::Esc | KeyCode::Char('h') => {
                    self.profile_conflict = None;
                    self.step = Step::ProfileName;
                }
                _ => {}
            },

            Step::VmMenu => match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.menu_index = (self.menu_index + 5) % 6;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.menu_index = (self.menu_index + 1) % 6;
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
                        self.inject_input.clear();
                        self.inject_items.clear();
                        self.inject_checked_for.clear();
                        self.inject_dest = "/root/inbox".to_string();
                        self.error = None;
                        self.step = Step::InjectPaths;
                        self.refresh_completions();
                    }
                    4 => {
                        self.delete_index = 0;
                        self.error = None;
                        self.step = Step::DeleteVm;
                    }
                    _ => self.step = Step::List,
                },
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::List,
                _ => {}
            },

            Step::DeleteVm => match code {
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
            },

            Step::ConfirmDelete => match code {
                KeyCode::Char('y') | KeyCode::Char('Y') => self.delete_selected_vm(),
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
                    self.step = Step::DeleteVm;
                }
                _ => {}
            },

            Step::RelinkPath => match code {
                KeyCode::Char(c) if !c.is_control() => self.relink_input.push(c),
                KeyCode::Backspace => {
                    self.relink_input.pop();
                }
                KeyCode::Enter => {
                    let path = absolute_path(&self.relink_input, &cwd());
                    match path {
                        Some(path)
                            if path.is_file() && disk::qcow2_virtual_size(&path).is_some() =>
                        {
                            if let (Some(id), Some(registry)) =
                                (self.confirm_remove, &self.registry)
                            {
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
            },

            Step::ImportPath => match code {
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
                    self.completion_index = (self.completion_index + self.completions.len() - 1)
                        % self.completions.len();
                }
                KeyCode::Down if !self.completions.is_empty() => {
                    self.completion_index = (self.completion_index + 1) % self.completions.len();
                }
                KeyCode::Enter => self.import_vm(),
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::List,
                _ => {}
            },

            Step::ExtractPath => {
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
                            self.error =
                                Some("Enter an absolute path inside the VM (no ..).".into());
                        }
                    }
                    KeyCode::Esc | KeyCode::Char('h') => self.step = Step::VmMenu,
                    _ => {}
                }
            }

            Step::ExtractDest if self.extract_overwrite.is_some() => match code {
                KeyCode::Enter => {
                    self.extract_overwrite = None;
                    self.start_extract();
                }
                _ => self.extract_overwrite = None,
            },

            Step::ExtractDest => match code {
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
                    self.completion_index = (self.completion_index + self.completions.len() - 1)
                        % self.completions.len();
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
            },

            Step::ExtractCommand => match code {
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
                KeyCode::Char('g') if ctrl => {
                    if let Some(registry) = &self.registry {
                        let vm_path = self
                            .found_vm
                            .as_ref()
                            .map(|(path, _)| path.clone())
                            .unwrap_or_default();
                        let _ =
                            registry.set_setting("extract_cmd_global", &self.extract_command_input);
                        let _ =
                            registry.remove_setting(&format!("extract_cmd:{}", vm_path.display()));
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
                        let _ =
                            registry.remove_setting(&format!("extract_cmd:{}", vm_path.display()));
                    }
                    self.load_extract_command();
                    self.error = None;
                    self.step = Step::EditMenu;
                }
                KeyCode::Esc => self.step = Step::EditMenu,
                _ => {}
            },

            Step::RamSize => match code {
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
            },

            Step::ConnectScript => match code {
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
                                self.error =
                                    Some(format!("failed to save the launch script: {err}"))
                            }
                        }
                    }
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::EditMenu,
                _ => {}
            },

            Step::EditNickname => match code {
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
                    if let Some(record) = self.vms.iter().find(|vm| Some(&vm.path) == path.as_ref())
                    {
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
            },

            Step::EditMemory => match code {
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
            },

            Step::EditMenu => match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.edit_index = (self.edit_index + 7) % 8;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.edit_index = (self.edit_index + 1) % 8;
                }
                KeyCode::Enter | KeyCode::Char('l') => match self.edit_index {
                    0 => {
                        self.found_vm = disk::find_vm(&cwd());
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
                    _ => self.step = Step::Start,
                },
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Start,
                _ => {}
            },

            Step::EditUsb => match code {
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
            },

            Step::UsbSudo => self.handle_usb_sudo_key(key),

            Step::EditNet => match code {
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
            },

            Step::ExpandSize => match code {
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
                                let out = cwd();
                                match generate::generate_expand(
                                    &disk_name,
                                    gib,
                                    &self.iso_dir,
                                    &out,
                                ) {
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
            },

            Step::DiskSize => match code {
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
                    Ok(gib) if gib >= 6 => {
                        match self.free_disk_gib.map(|free| disk_guard(free, gib)) {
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
                        }
                    }
                    _ => {
                        self.error =
                            Some("Enter a whole number of GiB, at least 6 (e.g. 10).".into())
                    }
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
            },

            Step::Network => match code {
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
            },

            Step::UsbAsk => match code {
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
            },

            Step::UsbSelect => match code {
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
            },

            Step::Account => self.handle_account_key(key),

            Step::GitAsk => match code {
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
                    self.error = None;
                    self.step = Step::GuiAsk;
                }
                KeyCode::Char('n') | KeyCode::Char('N') if self.git_config_prompt => {
                    self.git_import_config = false;
                    self.git_config = None;
                    self.git_config_warning = None;
                    self.error = None;
                    self.step = Step::GuiAsk;
                }
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    self.git = true;
                    self.git_config_prompt = true;
                    self.error = None;
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.git = false;
                    self.git_import_config = false;
                    self.git_config_prompt = false;
                    self.git_config = None;
                    self.git_config_warning = None;
                    self.error = None;
                    self.step = Step::GuiAsk;
                }
                KeyCode::Esc | KeyCode::Char('h') => {
                    if self.git_config_prompt {
                        self.git_config_prompt = false;
                    } else {
                        self.step = Step::Account;
                    }
                }
                _ => {}
            },

            Step::GuiAsk => match code {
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
            },

            Step::EditorAsk => match code {
                KeyCode::Up | KeyCode::Char('k') => {
                    self.editor_index =
                        (self.editor_index + Editor::ALL.len() - 1) % Editor::ALL.len();
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.editor_index = (self.editor_index + 1) % Editor::ALL.len();
                }
                KeyCode::Char('g') => self.editor_index = 0,
                KeyCode::Char('G') => self.editor_index = Editor::ALL.len() - 1,
                KeyCode::Enter | KeyCode::Char('l') => self.enter_tool_select(),
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::GuiAsk,
                _ => {}
            },

            Step::ToolSelect => match code {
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
            },

            Step::ToolAdd => match code {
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
            },

            Step::Packages => match code {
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
            },

            Step::CacheAsk => match code {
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
            },

            Step::InjectPaths => match code {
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
                    self.completion_index = (self.completion_index + self.completions.len() - 1)
                        % self.completions.len();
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
            },

            Step::InjectDest => match code {
                KeyCode::Char(c) if !c.is_control() => self.inject_dest.push(c),
                KeyCode::Backspace => {
                    self.inject_dest.pop();
                }
                KeyCode::Enter => self.start_inject(),
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::InjectPaths,
                _ => {}
            },

            Step::FileName => match code {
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
                    if name.contains('/') {
                        self.error = Some("File name cannot contain /.".into());
                    } else {
                        self.script_name = generate::unique_script_name(&cwd(), &name);
                        if self.nickname_input.trim().is_empty() {
                            self.nickname_input =
                                self.script_name.trim_end_matches(".sh").to_string();
                        }
                        self.error = None;
                        self.step = Step::Nickname;
                    }
                }
                KeyCode::Esc | KeyCode::Char('h') => self.step = Step::Packages,
                _ => {}
            },

            Step::Nickname => match code {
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
            },

            Step::Confirm => match code {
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
            },

            Step::Installing => {}

            Step::Done => {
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
    }

    /// Handle pasted text. The inject step splits pasted files and separates
    /// them with commas; elsewhere the paste replays as ordinary keystrokes.
    pub fn handle_paste(&mut self, text: &str) {
        match self.step {
            Step::InjectPaths => {
                let mut added = false;
                for raw in text.split([',', '\n', '\r']) {
                    let path = clean_pasted_path(raw);
                    if path.is_empty() {
                        continue;
                    }
                    if !self.inject_input.is_empty()
                        && !self.inject_input.ends_with(',')
                        && !self.inject_input.ends_with(' ')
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

    fn focus_field(&mut self, field: usize) {
        self.account_field = field;
        if self.vim_mode {
            if let Some(input) = self.account_input_mut() {
                input.mode = Mode::Normal;
            }
        }
    }

    fn handle_account_key(&mut self, key: KeyEvent) {
        let code = key.code;
        let vim = self.vim_mode;

        match code {
            KeyCode::Tab => {
                self.focus_field((self.account_field + 1) % 4);
                return;
            }
            KeyCode::BackTab => {
                self.focus_field((self.account_field + 3) % 4);
                return;
            }
            KeyCode::Up | KeyCode::Down => {
                let delta = if code == KeyCode::Up { 3 } else { 1 };
                self.focus_field((self.account_field + delta) % 4);
                return;
            }
            _ => {}
        }

        if self.account_field == 3 {
            match code {
                KeyCode::Char(' ') => self.autologin = !self.autologin,
                KeyCode::Char('y') | KeyCode::Char('Y') => self.autologin = true,
                KeyCode::Char('n') | KeyCode::Char('N') => self.autologin = false,
                KeyCode::Enter => match self.credentials_error() {
                    None => {
                        self.error = None;
                        self.git = false;
                        self.git_import_config = false;
                        self.git_config_prompt = false;
                        self.git_config = None;
                        self.git_config_warning = None;
                        self.step = Step::GitAsk;
                    }
                    Some((field, message)) => {
                        self.account_field = field;
                        self.error = Some(message);
                    }
                },
                KeyCode::Esc | KeyCode::Char('h') => {
                    self.step = if self.want_usb {
                        Step::UsbSelect
                    } else {
                        Step::UsbAsk
                    };
                }
                _ => {}
            }
            return;
        }

        // vim navigation between fields while in normal mode
        if vim
            && self
                .account_input()
                .map(|input| input.mode == Mode::Normal)
                .unwrap_or(false)
        {
            match code {
                KeyCode::Char('j') => {
                    self.focus_field((self.account_field + 1) % 4);
                    return;
                }
                KeyCode::Char('k') => {
                    self.focus_field((self.account_field + 3) % 4);
                    return;
                }
                _ => {}
            }
        }

        let outcome = self
            .account_input_mut()
            .map(|input| input.handle(key, vim))
            .unwrap_or(Outcome::Handled);

        match outcome {
            Outcome::Submit => {
                if self.account_field < 2 {
                    self.focus_field(self.account_field + 1);
                } else {
                    self.focus_field(3);
                }
            }
            Outcome::Cancel => {
                self.step = if self.want_usb {
                    Step::UsbSelect
                } else {
                    Step::UsbAsk
                };
            }
            Outcome::Handled => {}
        }
    }
}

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

/// Insert every missing language preset; existing names are kept.
fn restore_presets(registry: &registry::Registry) -> usize {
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

fn cwd() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Resolve a user supplied path to an absolute path (tilde expanded).
fn absolute_path(raw: &str, base: &Path) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let expanded = if raw == "~" {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(raw))
    } else if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    let path = if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    };
    Some(path.canonicalize().unwrap_or(path))
}

/// NICKNAME.log, or NICKNAME-1.log, NICKNAME-2.log, ... when the name is taken.
fn unique_log_path(dir: &Path, base: &str) -> PathBuf {
    let first = dir.join(format!("{base}.log"));
    if !first.exists() {
        return first;
    }
    let mut n = 1;
    loop {
        let candidate = dir.join(format!("{base}-{n}.log"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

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

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
        .unwrap_or(false)
}

fn sudo_cached(sudo: &str) -> bool {
    Command::new(sudo)
        .args(["-n", "true"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

/// argv used to run the helper: (program, args).
fn usb_helper_command(sudo: &str, helper: &Path, mode: SudoMode) -> (String, Vec<String>) {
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
fn run_usb_helper(sudo: &str, helper: &Path, mode: SudoMode, password: &str) -> Result<(), String> {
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
fn sudo_failure(stderr: &str) -> String {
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
    fn execute(&mut self) -> Result<String, String> {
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
fn usb_notice(dir: &Path, count: usize) -> String {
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

/// Keep a name boring enough for a file name and the generated shell
/// scripts: letters, digits, '.', '_' and '-'.
pub(crate) fn sanitize_stem(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(|c| c == '-' || c == '.').to_string();
    if cleaned.is_empty() {
        "vm".to_string()
    } else {
        cleaned
    }
}

/// Directories/files under the typed prefix, like nvim's wildmenu.
/// Starts at the root when the input is empty.
fn host_completions(input: &str, base: &Path) -> Vec<String> {
    // expand ~ the same way the path inputs do
    let expanded;
    let input = if input == "~" || input.starts_with("~/") {
        expanded = match std::env::var_os("HOME") {
            Some(home) => format!("{}{}", PathBuf::from(home).display(), &input[1..]),
            None => input.to_string(),
        };
        expanded.as_str()
    } else {
        input
    };
    let (dir, prefix) = if input.is_empty() {
        (PathBuf::from("/"), String::new())
    } else if input.ends_with('/') {
        (PathBuf::from(input), String::new())
    } else {
        let path = Path::new(input);
        let dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let prefix = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        (dir, prefix)
    };
    let dir = if dir.is_absolute() {
        dir
    } else {
        base.join(dir)
    };

    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&prefix) {
                return None;
            }
            let path = dir.join(&name);
            Some(format!(
                "{}{}",
                path.display(),
                if path.is_dir() { "/" } else { "" }
            ))
        })
        .collect();
    out.sort();
    out.dedup();
    out.truncate(8);
    out
}

/// Normalize one pasted inject entry: trim, drop quotes, turn `file://`
/// URIs into plain paths and decode their `%XX` escapes.
fn clean_pasted_path(raw: &str) -> String {
    let raw = raw.trim().trim_matches(['\'', '"']);
    match raw.strip_prefix("file://") {
        Some(uri) => percent_decode(uri),
        None => raw.to_string(),
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a comma/newline separated list of host paths.
pub fn parse_inject_items(input: &str) -> Vec<InjectItem> {
    let mut out: Vec<InjectItem> = Vec::new();
    for raw in input.split([',', '\n']) {
        let raw = raw.trim().trim_matches(['\'', '"']);
        if raw.is_empty() {
            continue;
        }
        let meta = std::fs::metadata(raw).ok();
        let is_dir = meta
            .as_ref()
            .map(|meta| meta.is_dir())
            .unwrap_or_else(|| raw.ends_with('/'));
        let path = raw.trim_end_matches('/').to_string();
        if !out.iter().any(|item| item.path == path) {
            out.push(InjectItem {
                path,
                is_dir,
                exists: meta.is_some(),
            });
        }
    }
    out
}

/// Normalize an absolute path inside the VM; rejects `..`.
fn normalize_vm_path(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Parse `pacman -Qu` output ("name old -> new") into package names.
pub fn parse_update_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

/// Packages with pending updates: pacman -Qu, or checkupdates when the
/// sync database is stale or read-only.
fn check_pacman_updates() -> Result<Vec<String>, String> {
    let mut errors: Vec<String> = Vec::new();
    for (program, args) in [("pacman", &["-Qu"][..]), ("checkupdates", &[][..])] {
        match Command::new(program).args(args).output() {
            Ok(out) => {
                let names = parse_update_names(&String::from_utf8_lossy(&out.stdout));
                // checkupdates exits 2 when there is nothing to update
                if out.status.success()
                    || !names.is_empty()
                    || (program == "checkupdates" && out.status.code() == Some(2))
                {
                    return Ok(names);
                }
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                if !err.is_empty() {
                    errors.push(format!("{program}: {err}"));
                }
            }
            Err(_) => {}
        }
    }
    if errors.is_empty() {
        Err("No pacman on this computer - updates cannot be checked.".into())
    } else {
        Err(errors.join(" | "))
    }
}

/// Newest Arch ISO published on the mirror.
fn fetch_latest_iso_date() -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "20", generate::MIRROR_ISO_LISTING])
        .output()
        .map_err(|err| format!("curl is not available: {err}"))?;
    if !out.status.success() {
        return Err(format!("could not reach the mirror ({})", out.status));
    }
    generate::latest_iso_date(&String::from_utf8_lossy(&out.stdout))
        .ok_or_else(|| "no Arch ISO found in the mirror listing".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn preset_choices_follow_the_stats_toggle() {
        let (registry, path) = temp_registry("stats-toggle");
        registry.set_setting("default_user", "sibox").unwrap();
        restore_presets(&registry);
        let mut app = App::with_registry(vec![], Some(registry));
        app.system_ram_gib = Some(64);
        app.start_new_vm();
        app.free_disk_gib = Some(64);

        // default is min: even the recommended profile pre-fills min stats
        let recommended = app
            .profiles
            .iter()
            .position(|profile| profile.name == "Rust (recommended)")
            .unwrap()
            + 1;
        app.choose_profile(recommended);
        assert_eq!(app.disk_input, "10");
        assert_eq!(app.memory_input, "4");

        // recommended: the min profile pre-fills the recommended stats
        app.stats_mode = profiles::Variant::Recommended;
        let min = app
            .profiles
            .iter()
            .position(|profile| profile.name == "Rust (min)")
            .unwrap()
            + 1;
        app.choose_profile(min);
        assert_eq!(app.disk_input, "30");
        assert_eq!(app.memory_input, "8");

        // edits to the counterpart profile are respected
        app.stats_mode = profiles::Variant::Min;
        let min_id = app.profiles[min - 1].id;
        app.registry
            .as_ref()
            .unwrap()
            .set_profile_setting(min_id, "default_ram", "6")
            .unwrap();
        app.choose_profile(recommended);
        assert_eq!(app.memory_input, "6");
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
        app.stats_mode = profiles::Variant::Recommended;
        app.start_new_vm();
        app.free_disk_gib = Some(64);
        let recommended = app
            .profiles
            .iter()
            .position(|profile| profile.name == "Rust (recommended)")
            .unwrap()
            + 1;
        app.choose_profile(recommended);
        assert_eq!(app.memory_input, "6");
        assert_eq!(app.disk_input, "30");

        // the min is kept when even it is above half: it is the requirement
        app.system_ram_gib = Some(6); // half = 3
        app.stats_mode = profiles::Variant::Min;
        let min = app
            .profiles
            .iter()
            .position(|profile| profile.name == "Rust (min)")
            .unwrap()
            + 1;
        app.choose_profile(min);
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

        // the git question backs to Account
        app.handle_key(key(KeyCode::Esc));
        assert_eq!(app.step, Step::Account);

        // config: no still continues to the GUI question
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.handle_key(key(KeyCode::Char('n')));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(!app.git_import_config);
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
        assert_eq!(app.step, Step::GuiAsk);
        assert!(app.git_import_config);
        assert_eq!(app.git_config.as_deref(), Some("[user]\n\tname = Test\n"));
        assert_eq!(app.git_config_warning, None);

        // a missing config warns instead of failing
        // SAFETY: as above; the value is only read by this test.
        unsafe { std::env::set_var("GIT_CONFIG_GLOBAL", dir.join("missing")) };
        app.step = Step::GitAsk;
        app.git_config_prompt = true;
        app.handle_key(key(KeyCode::Char('y')));
        assert_eq!(app.step, Step::GuiAsk);
        assert!(!app.git_import_config);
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
