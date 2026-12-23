//! Host platform facts: per-OS probes plus the pure decisions built on them.
//!
//! Everything that differs between Linux, macOS and Windows lives here.
//! The probes read the environment in `platform/<os>.rs`, selected at compile
//! time; the decision helpers take plain values, so the macOS and Windows
//! decisions can be tested on any host.
//!
//! Probe helpers for the other operating systems are compiled only on their
//! target, so on any one platform some of this looks unused.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
use linux as host;
#[cfg(target_os = "macos")]
use macos as host;
#[cfg(target_os = "windows")]
use windows as host;

/// The operating system, as far as path and hypervisor choices care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOs {
    Linux,
    MacOs,
    Windows,
}

/// CPU architecture, as far as QEMU acceleration cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Arm64,
}

/// The environment values the platform decisions are based on.
#[derive(Clone, Debug, Default)]
pub struct Env {
    pub home: Option<PathBuf>,
    pub xdg_data: Option<PathBuf>,
    pub xdg_config: Option<PathBuf>,
    pub appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
    pub program_files: Option<PathBuf>,
    pub program_w6432: Option<PathBuf>,
}

impl Env {
    pub fn from_process() -> Env {
        Env {
            home: home(),
            xdg_data: env_path("XDG_DATA_HOME"),
            xdg_config: env_path("XDG_CONFIG_HOME"),
            appdata: env_path("APPDATA"),
            local_appdata: env_path("LOCALAPPDATA"),
            program_files: env_path("ProgramFiles"),
            program_w6432: env_path("ProgramW6432"),
        }
    }
}

/// A path from an environment variable, ignoring empty values.
pub fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
}

/// A program found on `PATH`.
pub fn which(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(program))
        .find(|candidate| candidate.is_file())
}

/// The OS this build runs on.
pub fn os() -> HostOs {
    host::OS
}

/// The architecture of this build.
pub fn arch() -> Arch {
    arch_from(std::env::consts::ARCH)
}

/// Parse `std::env::consts::ARCH`-style names.
pub fn arch_from(name: &str) -> Arch {
    match name {
        "aarch64" | "arm64" => Arch::Arm64,
        _ => Arch::X86_64,
    }
}

/// The user's home folder: `HOME` first (bash sets it on Windows too), then
/// the platform's own variable.
pub fn home() -> Option<PathBuf> {
    host::home()
}

/// Where app data lives: the registry, the ISO cache and the VMs.
pub fn data_dir() -> PathBuf {
    data_dir_for(host::OS, &Env::from_process())
}

/// An explicit `XDG_DATA_HOME` wins everywhere (users set it on purpose);
/// otherwise each platform gets its own spot.
pub fn data_dir_for(os: HostOs, env: &Env) -> PathBuf {
    if let Some(xdg) = &env.xdg_data {
        return xdg.clone();
    }
    let base = match os {
        HostOs::Linux => env
            .home
            .as_ref()
            .map(|home| home.join(".local").join("share")),
        HostOs::MacOs => env
            .home
            .as_ref()
            .map(|home| home.join("Library").join("Application Support")),
        HostOs::Windows => env.local_appdata.clone().or_else(|| env.appdata.clone()),
    };
    base.unwrap_or_else(|| PathBuf::from("."))
}

/// Where git looks for the global config, in order.
pub fn git_config_candidates(
    os: HostOs,
    home: &Path,
    xdg: Option<&Path>,
    appdata: Option<&Path>,
) -> Vec<PathBuf> {
    let xdg_config = match xdg {
        Some(xdg) => xdg.join("git").join("config"),
        None => home.join(".config").join("git").join("config"),
    };
    let mut out = vec![home.join(".gitconfig")];
    if os == HostOs::Windows {
        if let Some(appdata) = appdata {
            out.push(appdata.join("Git").join("config"));
        }
    }
    out.push(xdg_config);
    out
}

/// Free space in GiB on the filesystem holding `path`.
pub fn free_disk_gib(path: &Path) -> Option<u64> {
    host::free_disk_gib(path)
}

/// The POSIX implementation shared by the Linux and macOS probes.
fn df_free_disk_gib(path: &Path) -> Option<u64> {
    let path = existing_ancestor(path);
    let out = std::process::Command::new("df")
        .arg("-kP")
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_df(&String::from_utf8_lossy(&out.stdout))
}

/// Nearest existing ancestor of `path` (`.` when nothing matches).
fn existing_ancestor(path: &Path) -> &Path {
    let mut current = path;
    while !current.exists() {
        match current.parent() {
            Some(parent) => current = parent,
            None => return Path::new("."),
        }
    }
    current
}

/// Available space in GiB from `df -kP` output (rounded down: never
/// overestimate the free space).
fn parse_df(text: &str) -> Option<u64> {
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let fields: Vec<&str> = line.split_whitespace().collect();
    let available_kb = fields.get(3)?.parse::<u64>().ok()?;
    Some(available_kb / (1024 * 1024))
}

/// Whether the host can use KVM.
pub fn kvm_available() -> bool {
    host::kvm_available()
}

/// QEMU accelerator options: the accelerator and the matching `-cpu`.
pub fn accel_args(os: HostOs, arch: Arch, kvm: bool) -> Vec<&'static str> {
    match os {
        HostOs::Linux if kvm => vec!["-accel kvm", "-cpu host"],
        // no hardware acceleration for an x86_64 guest on an ARM Mac
        HostOs::MacOs if arch == Arch::X86_64 => vec!["-accel hvf", "-cpu host"],
        // WHPX needs the Windows Hypervisor Platform feature; `max` also
        // works when it falls back to TCG
        HostOs::Windows => vec!["-accel whpx", "-cpu max"],
        // pure emulation
        _ => vec!["-accel tcg", "-cpu max"],
    }
}

/// The accel options for this host.
pub fn accel_args_now() -> Vec<&'static str> {
    accel_args(os(), arch(), kvm_available())
}

/// The accel options for this host, ready to go on a shell line.
pub fn accel_line() -> String {
    accel_args_now().join(" ")
}

/// Where a bash may be, best first (the generated VM scripts are bash).
pub fn bash_candidates(os: HostOs, env: &Env) -> Vec<String> {
    match os {
        HostOs::Windows => {
            let mut out = vec!["bash.exe".to_string()];
            for root in [env.program_files.as_deref(), env.program_w6432.as_deref()]
                .into_iter()
                .flatten()
            {
                out.push(
                    root.join("Git")
                        .join("bin")
                        .join("bash.exe")
                        .display()
                        .to_string(),
                );
            }
            if let Some(local) = &env.local_appdata {
                out.push(
                    local
                        .join("Programs")
                        .join("Git")
                        .join("bin")
                        .join("bash.exe")
                        .display()
                        .to_string(),
                );
            }
            out
        }
        _ => vec!["bash".to_string()],
    }
}

/// USB passthrough discovery is Linux-only (sysfs + udev).
pub fn usb_supported() -> bool {
    os() == HostOs::Linux
}

/// The bash to run generated scripts with (Git Bash on Windows).
pub fn bash() -> Option<PathBuf> {
    host::bash()
}

/// Total physical RAM in GiB, or `None` when it cannot be detected.
pub fn ram_gib() -> Option<u64> {
    host::ram_gib()
}

/// KiB to GiB, rounded to the nearest GiB: the kernel reserves a bit, so
/// the reported total is slightly under the installed size.
pub fn kb_to_gib(kb: u64) -> u64 {
    (kb + 512 * 1024) / (1024 * 1024)
}

/// Bytes to GiB (see [`kb_to_gib`]).
pub fn bytes_to_gib(bytes: u64) -> u64 {
    kb_to_gib(bytes / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_df_available_space() {
        let df = "Filesystem     1024-blocks     Used Available Capacity Mounted on\n/dev/mapper/root 122918912 93690908  27457700      78% /home\n";
        assert_eq!(parse_df(df), Some(26));
        assert_eq!(parse_df(""), None);
        assert_eq!(
            parse_df("Filesystem 1K-blocks Used Available\nnonsense\n"),
            None
        );
    }

    #[test]
    fn walks_up_to_an_existing_folder() {
        let missing = Path::new("/definitely/not/here");
        assert_eq!(existing_ancestor(missing), Path::new("/"));
        let dir = std::env::temp_dir();
        assert_eq!(
            existing_ancestor(&dir.join("silicon-box-does-not-exist")),
            dir
        );
    }

    #[test]
    fn arch_names_map_to_the_accel_relevant_arch() {
        assert_eq!(arch_from("x86_64"), Arch::X86_64);
        assert_eq!(arch_from("aarch64"), Arch::Arm64);
        assert_eq!(arch_from("arm64"), Arch::Arm64);
        assert_eq!(arch_from("something-else"), Arch::X86_64);
    }

    #[test]
    fn data_dir_follows_the_platform() {
        let env = Env {
            home: Some(PathBuf::from("/home/me")),
            ..Env::default()
        };
        assert_eq!(
            data_dir_for(HostOs::Linux, &env),
            PathBuf::from("/home/me/.local/share")
        );
        assert_eq!(
            data_dir_for(HostOs::MacOs, &env),
            PathBuf::from("/home/me/Library/Application Support")
        );

        let windows = Env {
            home: Some(PathBuf::from("C:/Users/me")),
            local_appdata: Some(PathBuf::from("C:/Users/me/AppData/Local")),
            ..Env::default()
        };
        assert_eq!(
            data_dir_for(HostOs::Windows, &windows),
            PathBuf::from("C:/Users/me/AppData/Local")
        );

        // roaming appdata is the fallback, then the home folder
        let roaming = Env {
            home: Some(PathBuf::from("C:/Users/me")),
            appdata: Some(PathBuf::from("C:/Users/me/AppData/Roaming")),
            ..Env::default()
        };
        assert_eq!(
            data_dir_for(HostOs::Windows, &roaming),
            PathBuf::from("C:/Users/me/AppData/Roaming")
        );
        assert_eq!(
            data_dir_for(HostOs::Windows, &Env::default()),
            PathBuf::from(".")
        );
    }

    #[test]
    fn an_explicit_xdg_data_home_wins() {
        let env = Env {
            home: Some(PathBuf::from("/home/me")),
            xdg_data: Some(PathBuf::from("/data")),
            local_appdata: Some(PathBuf::from("C:/Local")),
            ..Env::default()
        };
        for os in [HostOs::Linux, HostOs::MacOs, HostOs::Windows] {
            assert_eq!(data_dir_for(os, &env), PathBuf::from("/data"));
        }
    }

    #[test]
    fn git_config_candidates_follow_git() {
        let home = Path::new("/home/me");
        assert_eq!(
            git_config_candidates(HostOs::Linux, home, Some(Path::new("/xdg")), None),
            vec![
                PathBuf::from("/home/me/.gitconfig"),
                PathBuf::from("/xdg/git/config"),
            ]
        );
        assert_eq!(
            git_config_candidates(HostOs::MacOs, home, None, None)[1],
            PathBuf::from("/home/me/.config/git/config")
        );
        // Windows git reads the global config from %APPDATA%\Git\config
        assert_eq!(
            git_config_candidates(
                HostOs::Windows,
                home,
                None,
                Some(Path::new("C:/Users/me/AppData/Roaming"))
            ),
            vec![
                PathBuf::from("/home/me/.gitconfig"),
                PathBuf::from("C:/Users/me/AppData/Roaming/Git/config"),
                PathBuf::from("/home/me/.config/git/config"),
            ]
        );
    }

    #[test]
    fn acceleration_matches_the_platform() {
        assert_eq!(
            accel_args(HostOs::Linux, Arch::X86_64, true),
            vec!["-accel kvm", "-cpu host"]
        );
        assert_eq!(
            accel_args(HostOs::Linux, Arch::X86_64, false),
            vec!["-accel tcg", "-cpu max"]
        );
        assert_eq!(
            accel_args(HostOs::MacOs, Arch::X86_64, false),
            vec!["-accel hvf", "-cpu host"]
        );
        // Apple Silicon cannot run an x86_64 guest under HVF
        assert_eq!(
            accel_args(HostOs::MacOs, Arch::Arm64, false),
            vec!["-accel tcg", "-cpu max"]
        );
        assert_eq!(
            accel_args(HostOs::Windows, Arch::X86_64, false),
            vec!["-accel whpx", "-cpu max"]
        );
    }

    #[test]
    fn bash_candidates_cover_git_for_windows() {
        let env = Env {
            program_files: Some(PathBuf::from("C:/Program Files")),
            local_appdata: Some(PathBuf::from("C:/Users/me/AppData/Local")),
            ..Env::default()
        };
        let candidates = bash_candidates(HostOs::Windows, &env);
        assert_eq!(candidates[0], "bash.exe");
        assert!(candidates.contains(&"C:/Program Files/Git/bin/bash.exe".to_string()));
        assert!(
            candidates.contains(&"C:/Users/me/AppData/Local/Programs/Git/bin/bash.exe".to_string())
        );
        assert_eq!(bash_candidates(HostOs::Linux, &env), vec!["bash"]);
    }

    #[test]
    fn sizes_round_to_the_nearest_gib() {
        assert_eq!(kb_to_gib(16_317_424), 16);
        assert_eq!(bytes_to_gib(17_179_869_184), 16);
    }
}
