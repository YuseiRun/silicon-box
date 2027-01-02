//! Shared types, constants and the installer job state.

use crate::{host, input::TextInput, packages};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver},
    },
    thread,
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
    DuplicateConfirm,
    DuplicateName,
    UpdateRulesConfirm,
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
    SudoCommands,
    GitAsk,
    SshKey,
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
    EditSudo,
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
pub const DEFAULT_KEYS: [(&str, &str); 11] = [
    ("default_disk", "Disk size (GiB)"),
    ("default_ram", "RAM (GiB)"),
    ("default_tool", "AI tool package"),
    ("default_user", "Username"),
    ("default_password", "Password"),
    ("default_packages", "Extra packages"),
    ("vm_dir", "VM folder"),
    ("extract_cmd_global", "Extract command"),
    ("iso_dir", "ISO folder"),
    ("default_extract_dest", "Extract destination"),
    ("default_ssh_key", "SSH key"),
];

/// Which SSH key should be installed in a VM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshKeyChoice {
    None,
    /// Generate a fresh ed25519 key inside the VM.
    Create,
    /// Copy an existing key (from the host or the silicon-box library).
    Import(host::SshKeyEntry),
}

impl SshKeyChoice {
    /// Human readable summary used in the recap and defaults list.
    pub fn summary(&self) -> String {
        match self {
            SshKeyChoice::None => "none".to_string(),
            SshKeyChoice::Create => "create a new key in the VM".to_string(),
            SshKeyChoice::Import(entry) => match entry.source {
                host::SshKeySource::Host => format!("{} (this machine)", entry.name),
                host::SshKeySource::Managed => {
                    format!("{} (silicon-box)", entry.name)
                }
            },
        }
    }

    /// Value stored in the registry for the `default_ssh_key` setting.
    pub fn default_value(&self) -> String {
        match self {
            SshKeyChoice::None => "none".to_string(),
            SshKeyChoice::Create => "create".to_string(),
            SshKeyChoice::Import(entry) => {
                let prefix = match entry.source {
                    host::SshKeySource::Host => "import",
                    host::SshKeySource::Managed => "managed",
                };
                format!("{prefix}:{}", entry.path.display())
            }
        }
    }
}

/// The stored default SSH key value, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SshKeyDefault {
    None,
    Create,
    Managed(PathBuf),
    Import(PathBuf),
}

impl SshKeyDefault {
    pub fn label(&self) -> String {
        match self {
            SshKeyDefault::None => "None".to_string(),
            SshKeyDefault::Create => "Create a new key in the VM".to_string(),
            SshKeyDefault::Managed(path) => {
                let name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| path.display().to_string());
                format!("{name} (silicon-box: {})", path.display())
            }
            SshKeyDefault::Import(path) => format!("Import {}", path.display()),
        }
    }
}

/// Parse a stored default. An empty value means "not set".
pub fn parse_ssh_key_default(value: &str) -> Option<SshKeyDefault> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if value == "none" {
        return Some(SshKeyDefault::None);
    }
    if value == "create" {
        return Some(SshKeyDefault::Create);
    }
    if let Some(path) = value.strip_prefix("managed:") {
        return Some(SshKeyDefault::Managed(PathBuf::from(path)));
    }
    if let Some(path) = value.strip_prefix("import:") {
        return Some(SshKeyDefault::Import(PathBuf::from(path)));
    }
    // be forgiving of hand-edited values: treat a path as an import
    Some(SshKeyDefault::Import(PathBuf::from(value)))
}

/// Friendly value shown in the Defaults list.
pub fn ssh_default_label(value: &str) -> String {
    match parse_ssh_key_default(value) {
        Some(default) => default.label(),
        None => "(not set)".to_string(),
    }
}

/// Where the shared SSH key screen was opened from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshKeyOrigin {
    Wizard,
    Edit,
    Defaults,
}

/// Initial values used when nothing is stored in the registry.
pub const INITIAL_DISK: &str = "10";
pub const INITIAL_RAM: &str = "4";
pub const INITIAL_USER: &str = "sibox";
pub const INITIAL_PASSWORD: &str = "";

/// Entries in the Settings menu (see `draw_settings`).
pub const SETTINGS_ITEMS: usize = 9;

/// Built-in extract command; `$SRC`, `$OUT`, `$IMAGE_NAME` and
/// `$EXTRACT_PATH` are exported in the appliance.
pub const DEFAULT_EXTRACT_COMMAND: &str = r#"cp -a "$SRC" "$OUT"/"#;

/// AI coding CLI options, checked against pacman/AUR in the background.
pub const TOOL_CANDIDATES: [(&str, &str); 11] = [
    ("opencode", "opencode"),
    ("Claude Code", "claude-code"),
    ("Kilo CLI", "kilo-bin"),
    ("Aider", "aider-chat"),
    ("Cline", "cline-cli"),
    ("Goose", "goose-cli"),
    ("Crush", "crush-bin"),
    ("Pi", "pi"),
    ("Codex CLI", "openai-codex"),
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

/// SSH-key-edit stages, in order.
pub const EDIT_SSH_STAGES: [&str; 4] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Updating the SSH key",
    "Finishing up",
];

/// Connectivity-edit stages, in order.
pub const EDIT_NET_STAGES: [&str; 4] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Updating the firewall",
    "Finishing up",
];

/// Sudo-edit stages, in order.
pub const EDIT_SUDO_STAGES: [&str; 4] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Updating sudo commands",
    "Finishing up",
];

/// Update-rules stages, in order.
pub const UPDATE_RULES_STAGES: [&str; 4] = [
    "Preparing the Arch ISO",
    "Booting the appliance",
    "Updating VM rules",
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
    EditSsh,
    EditSudo,
    Extract,
    Inject,
    UpdateIso,
    UpdateRules,
}

impl Job {
    pub fn script(self) -> &'static str {
        match self {
            Job::Install => "install-vm.sh",
            Job::Expand => "expand-vm.sh",
            Job::EditNet => "edit-net-vm.sh",
            Job::EditSsh => "edit-ssh-vm.sh",
            Job::EditSudo => "edit-sudo-vm.sh",
            Job::Extract => "extract-vm.sh",
            Job::Inject => "inject-vm.sh",
            Job::UpdateIso => "update-iso.sh",
            Job::UpdateRules => "update-rules-vm.sh",
        }
    }

    pub fn stages(self) -> &'static [&'static str] {
        match self {
            Job::Install => &STAGES,
            Job::Expand => &EXPAND_STAGES,
            Job::EditNet => &EDIT_NET_STAGES,
            Job::EditSsh => &EDIT_SSH_STAGES,
            Job::EditSudo => &EDIT_SUDO_STAGES,
            Job::Extract | Job::Inject => &EXTRACT_STAGES,
            Job::UpdateIso => &UPDATE_STAGES,
            Job::UpdateRules => &UPDATE_RULES_STAGES,
        }
    }

    pub fn success_title(self) -> &'static str {
        match self {
            Job::Install => "VM created successfully!",
            Job::Expand => "VM expanded successfully!",
            Job::EditNet => "Connectivity updated!",
            Job::EditSsh => "SSH key updated!",
            Job::EditSudo => "Sudo commands updated!",
            Job::Extract => "Files extracted!",
            Job::Inject => "Files injected!",
            Job::UpdateIso => "Arch ISO updated!",
            Job::UpdateRules => "VM rules updated!",
        }
    }

    /// What the quit toast calls the running job.
    pub fn operation(self) -> &'static str {
        match self {
            Job::Install => "creating a VM",
            Job::Expand => "expanding the VM disk",
            Job::EditNet => "editing the VM connectivity",
            Job::EditSsh => "editing the VM SSH key",
            Job::EditSudo => "editing the VM sudo commands",
            Job::Extract => "extracting files",
            Job::Inject => "injecting files",
            Job::UpdateIso => "updating the Arch ISO",
            Job::UpdateRules => "updating VM rules",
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
    /// pid of the running script (it leads its own process group), for kill()
    pub pid: Arc<Mutex<Option<u32>>>,
}

impl InstallState {
    /// Spawn the job's script in `dir` and stream its output back.
    pub fn start(dir: &Path, job: Job) -> Self {
        let (tx, rx) = mpsc::channel();
        let dir = dir.to_path_buf();
        let pid = Arc::new(Mutex::new(None));
        let worker_pid = pid.clone();

        thread::spawn(move || {
            let mut command = Command::new("bash");
            command
                .arg("-c")
                .arg(format!("exec bash {} 2>&1", job.script()))
                .current_dir(&dir)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(unix)]
            {
                // own process group, so a kill reaches QEMU as well
                use std::os::unix::process::CommandExt;
                command.process_group(0);
            }
            let child = command.spawn();

            let mut child = match child {
                Ok(child) => child,
                Err(err) => {
                    let _ = tx.send(InstallMsg::Done(Err(err.to_string())));
                    return;
                }
            };
            *worker_pid.lock().unwrap() = Some(child.id());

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
            *worker_pid.lock().unwrap() = None;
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
            pid,
        }
    }

    /// Stop the running script and the VM it started (its whole process
    /// group gets a TERM, so the script's cleanup trap runs).
    pub fn kill(&self) {
        let Some(pid) = *self.pid.lock().unwrap() else {
            return;
        };
        #[cfg(unix)]
        {
            let _ = Command::new("kill")
                .args(["-TERM", &format!("-{pid}")])
                .status();
        }
        #[cfg(not(unix))]
        {
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &pid.to_string()])
                .status();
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
        Job::EditSsh => {
            if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                0
            } else if line.contains(">> booting the appliance") {
                1
            } else if line.contains("### [guest] ssh key") {
                2
            } else {
                return None;
            }
        }
        Job::EditSudo => {
            if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                0
            } else if line.contains(">> booting the appliance") {
                1
            } else if line.contains("### [guest] sudoers") {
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
        Job::UpdateRules => {
            if line.contains(">> downloading") || line.contains(">> extracting kernel") {
                0
            } else if line.contains(">> booting the appliance") {
                1
            } else if line.contains("### [guest] rules") {
                2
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_labels_and_packages() {
        assert_eq!(
            Editor::ALL.map(Editor::label),
            ["vi", "vim", "neovim", "none"]
        );
        assert_eq!(
            Editor::ALL.map(Editor::package),
            [Some("vi"), Some("vim"), Some("neovim"), None]
        );
    }

    #[test]
    fn net_modes_have_labels_keys_and_letters() {
        for mode in NetMode::ALL {
            assert!(!mode.label().is_empty());
            assert!(!mode.short().is_empty());
            assert_eq!(NetMode::from_key(mode.key()), Some(mode));
            assert!(mode.letter().is_ascii_uppercase());
        }
        assert_eq!(NetMode::from_key("bogus"), None);
        assert!(NetMode::InternetAndLan.needs_network());
        assert!(NetMode::InternetOnly.needs_network());
        assert!(NetMode::LanOnly.needs_network());
        assert!(!NetMode::None.needs_network());
        assert_eq!(NetMode::None.short(), "None");
        assert_eq!(NetMode::InternetOnly.letter(), 'I');
    }

    #[test]
    fn disk_guard_keeps_a_margin() {
        assert_eq!(recommended_disk_gib(0), 0);
        assert_eq!(recommended_disk_gib(101), 50);
        assert_eq!(disk_guard(100, 101), DiskVerdict::TooLarge);
        assert_eq!(disk_guard(100, 100), DiskVerdict::Tight);
        assert_eq!(disk_guard(100, 60), DiskVerdict::Tight);
        assert_eq!(disk_guard(100, 49), DiskVerdict::Ok);
        assert_eq!(disk_guard(0, 0), DiskVerdict::Ok);
    }

    #[test]
    fn jobs_have_scripts_stages_and_titles() {
        let jobs = [
            Job::Install,
            Job::Expand,
            Job::EditNet,
            Job::EditSsh,
            Job::EditSudo,
            Job::Extract,
            Job::Inject,
            Job::UpdateIso,
            Job::UpdateRules,
        ];
        for job in jobs {
            assert!(job.script().ends_with(".sh"));
            assert!(!job.stages().is_empty());
            assert!(!job.success_title().is_empty());
            assert!(!job.operation().is_empty());
        }
        assert_eq!(Job::Install.stages(), &STAGES);
        assert_eq!(Job::Expand.stages(), &EXPAND_STAGES);
        assert_eq!(Job::EditNet.stages(), &EDIT_NET_STAGES);
        assert_eq!(Job::EditSsh.stages(), &EDIT_SSH_STAGES);
        assert_eq!(Job::EditSudo.stages(), &EDIT_SUDO_STAGES);
        assert_eq!(Job::Extract.stages(), &EXTRACT_STAGES);
        assert_eq!(Job::Inject.stages(), &EXTRACT_STAGES);
        assert_eq!(Job::UpdateIso.stages(), &UPDATE_STAGES);
        assert_eq!(Job::UpdateRules.stages(), &UPDATE_RULES_STAGES);
        assert_eq!(Job::EditSudo.script(), "edit-sudo-vm.sh");
        assert_eq!(Job::UpdateRules.script(), "update-rules-vm.sh");
    }

    #[test]
    fn every_stage_line_maps_for_every_job() {
        let cases = [
            (Job::Install, ">> creating vm.qcow2", 0),
            (Job::Install, ">> downloading the Arch ISO", 1),
            (Job::Install, ">> extracting kernel and initrd", 1),
            (Job::Install, ">> booting the installer VM", 2),
            (Job::Install, "### [guest] partitioning", 3),
            (Job::Install, "### [guest] pacstrap", 4),
            (Job::Install, "### [guest] target setup", 5),
            (Job::Install, "### [target] opencode", 6),
            (Job::Expand, ">> growing vm.qcow2", 0),
            (Job::Expand, ">> downloading the Arch ISO", 1),
            (Job::Expand, ">> extracting kernel", 1),
            (Job::Expand, ">> booting the appliance", 2),
            (Job::Expand, "### [guest] partition", 3),
            (Job::Expand, "### [guest] filesystem", 4),
            (Job::EditNet, ">> downloading", 0),
            (Job::EditNet, ">> extracting kernel", 0),
            (Job::EditNet, ">> booting the appliance", 1),
            (Job::EditNet, "### [guest] firewall", 2),
            (Job::EditSsh, ">> downloading", 0),
            (Job::EditSsh, ">> extracting kernel", 0),
            (Job::EditSsh, ">> booting the appliance", 1),
            (Job::EditSsh, "### [guest] ssh key", 2),
            (Job::EditSudo, ">> downloading", 0),
            (Job::EditSudo, ">> extracting kernel", 0),
            (Job::EditSudo, ">> booting the appliance", 1),
            (Job::EditSudo, "### [guest] sudoers", 2),
            (Job::Extract, ">> downloading", 0),
            (Job::Extract, ">> booting the appliance", 1),
            (Job::Extract, "### [guest] mount", 2),
            (Job::Extract, "### [guest] copy", 3),
            (Job::Inject, ">> extracting kernel", 0),
            (Job::Inject, ">> booting the appliance", 1),
            (Job::Inject, "### [guest] mount", 2),
            (Job::Inject, "### [guest] copy", 3),
            (Job::UpdateIso, ">> downloading the new ISO", 0),
            (Job::UpdateIso, ">> swapping in the new ISO", 1),
            (Job::UpdateRules, ">> downloading the Arch ISO", 0),
            (Job::UpdateRules, ">> extracting kernel and initrd", 0),
            (Job::UpdateRules, ">> booting the appliance", 1),
            (Job::UpdateRules, "### [guest] rules", 2),
        ];
        for (job, line, stage) in cases {
            assert_eq!(stage_for_line(job, line), Some(stage), "{job:?}: {line}");
        }
        for job in [
            Job::Install,
            Job::Expand,
            Job::EditNet,
            Job::EditSsh,
            Job::EditSudo,
            Job::Extract,
            Job::Inject,
            Job::UpdateIso,
            Job::UpdateRules,
        ] {
            assert_eq!(stage_for_line(job, "random noise"), None, "{job:?}");
        }
    }

    #[test]
    fn sanitize_strips_escapes_and_controls() {
        assert_eq!(sanitize("\x1b[32mOK\x1b[0m"), "OK");
        assert_eq!(sanitize("\x1b]0;title\x07text"), "text");
        assert_eq!(sanitize("\x1b]0;title\x1b\\text"), "text");
        assert_eq!(sanitize("\x1bXrest"), "rest");
        assert_eq!(sanitize("tail\x1b"), "tail");
        assert_eq!(sanitize("pkg  10%\rpkg 100%"), "pkg 100%");
        assert_eq!(sanitize("a\nb"), "ab");
        assert_eq!(sanitize("tab\tkept"), "tab\tkept");
        assert_eq!(sanitize("\x01\x02"), "");
    }

    #[test]
    fn sanitize_clamps_long_lines() {
        let long = "x".repeat(400);
        assert_eq!(sanitize(&long).chars().count(), 300);
        // 300 is still fine
        let exact = "y".repeat(300);
        assert_eq!(sanitize(&exact), exact);
    }

    #[test]
    fn install_state_streams_output_and_result() {
        let dir = std::env::temp_dir().join(format!("silicon-box-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("expand-vm.sh"),
            "#!/bin/bash\necho hello\necho '### [guest] filesystem'\n",
        )
        .unwrap();

        let state = InstallState::start(&dir, Job::Expand);
        let mut lines = Vec::new();
        let result = loop {
            match state.rx.recv().unwrap() {
                InstallMsg::Line(line) => lines.push(line),
                InstallMsg::Done(result) => break result,
            }
        };
        assert_eq!(result, Ok(()));
        assert_eq!(lines, ["hello", "### [guest] filesystem"]);

        // a failing script reports its exit status
        std::fs::write(dir.join("expand-vm.sh"), "#!/bin/bash\nexit 7\n").unwrap();
        let state = InstallState::start(&dir, Job::Expand);
        let result = loop {
            match state.rx.recv().unwrap() {
                InstallMsg::Line(_) => {}
                InstallMsg::Done(result) => break result,
            }
        };
        assert!(result.unwrap_err().contains("installer exited"));

        std::fs::remove_dir_all(&dir).unwrap();
    }
}
