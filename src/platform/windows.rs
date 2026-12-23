//! Windows probes: no KVM, CIM memory, and where Git Bash lives.

use std::path::{Path, PathBuf};

use super::{Env, HostOs, bash_candidates, bytes_to_gib, env_path, which};

pub const OS: HostOs = HostOs::Windows;

pub fn home() -> Option<PathBuf> {
    // Git Bash sets HOME; a native launch has USERPROFILE
    env_path("HOME").or_else(|| env_path("USERPROFILE"))
}

/// QEMU on Windows uses WHPX or TCG, never KVM.
pub fn kvm_available() -> bool {
    false
}

pub fn ram_gib() -> Option<u64> {
    // Get-CimInstance is the supported replacement for wmic
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let bytes = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(bytes_to_gib(bytes))
}

pub fn bash() -> Option<PathBuf> {
    let env = Env::from_process();
    for candidate in bash_candidates(OS, &env) {
        if candidate == "bash.exe" {
            if let Some(found) = which(&candidate) {
                return Some(found);
            }
            continue;
        }
        let path = PathBuf::from(&candidate);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub fn free_disk_gib(path: &Path) -> Option<u64> {
    let path = super::existing_ancestor(path);
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$root = [System.IO.Path]::GetPathRoot($args[0]); (New-Object System.IO.DriveInfo($root)).AvailableFreeSpace",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let bytes = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse::<u64>()
        .ok()?;
    Some(bytes_to_gib(bytes))
}
