//! macOS probes: no KVM, `sysctl` memory and `$HOME`.

use std::path::{Path, PathBuf};

use super::{HostOs, bytes_to_gib, env_path};

pub const OS: HostOs = HostOs::MacOs;

pub fn home() -> Option<PathBuf> {
    env_path("HOME")
}

/// QEMU on macOS uses HVF, never KVM.
pub fn kvm_available() -> bool {
    false
}

pub fn ram_gib() -> Option<u64> {
    let out = std::process::Command::new("sysctl")
        .args(["-n", "hw.memsize"])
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
    Some(PathBuf::from("bash"))
}

pub fn free_disk_gib(path: &Path) -> Option<u64> {
    super::df_free_disk_gib(path)
}
