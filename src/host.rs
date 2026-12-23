//! Facts about the host machine, read without extra dependencies.

/// Total physical RAM in GiB, or `None` when it cannot be detected.
pub fn total_ram_gib() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|text| parse_meminfo(&text))
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        let bytes = String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .ok()?;
        Some(kb_to_gib(bytes / 1024))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        None
    }
}

/// Half of the host RAM: the most a VM gets without asking first.
pub fn ram_limit_gib(total: u64) -> u64 {
    total / 2
}

/// KiB to GiB, rounded to the nearest GiB: MemTotal is a bit under the
/// installed size because the kernel reserves some.
fn kb_to_gib(kb: u64) -> u64 {
    (kb + 512 * 1024) / (1024 * 1024)
}

/// Pull `MemTotal` out of `/proc/meminfo`.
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
    fn the_limit_is_half() {
        assert_eq!(ram_limit_gib(16), 8);
        assert_eq!(ram_limit_gib(12), 6);
        assert_eq!(ram_limit_gib(7), 3);
    }
}
