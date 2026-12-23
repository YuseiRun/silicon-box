//! Linux probes: KVM, /proc memory and `$HOME`.

use std::path::{Path, PathBuf};

use super::{HostOs, env_path, kb_to_gib};

pub const OS: HostOs = HostOs::Linux;

pub fn home() -> Option<PathBuf> {
    env_path("HOME")
}

pub fn kvm_available() -> bool {
    Path::new("/dev/kvm").exists()
}

pub fn ram_gib() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    parse_meminfo(&text)
}

pub fn bash() -> Option<PathBuf> {
    Some(PathBuf::from("bash"))
}

pub fn free_disk_gib(path: &Path) -> Option<u64> {
    super::df_free_disk_gib(path)
}

/// Pull `MemTotal` out of `/proc/meminfo` and turn it into GiB.
fn parse_meminfo(text: &str) -> Option<u64> {
    let kb = text.lines().find_map(|line| {
        let value = line.strip_prefix("MemTotal:")?.trim();
        let value = value.strip_suffix("kB").unwrap_or(value).trim();
        value.parse::<u64>().ok()
    })?;
    Some(kb_to_gib(kb))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_memtotal_in_gib() {
        let meminfo = "MemTotal:       16317424 kB\nMemFree:         1234567 kB\n";
        assert_eq!(parse_meminfo(meminfo), Some(16));
        assert_eq!(parse_meminfo("MemTotal: 8388608 kB\n"), Some(8));
    }

    #[test]
    fn ignores_a_missing_memtotal() {
        assert_eq!(parse_meminfo("MemFree: 1024 kB\n"), None);
        assert_eq!(parse_meminfo(""), None);
    }

    #[test]
    fn kvm_is_whatever_the_host_has() {
        assert_eq!(kvm_available(), std::path::Path::new("/dev/kvm").exists());
    }
}
