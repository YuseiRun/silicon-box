//! Facts about the host machine, read without extra dependencies.

use std::path::{Path, PathBuf};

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

/// Free space in GiB on the filesystem holding `path`, or `None` when it
/// cannot be detected (walks up to the nearest existing ancestor).
pub fn free_disk_gib(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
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
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

/// Nearest existing ancestor of `path` (`. ` when nothing matches).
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

/// Half of the host RAM: the most a VM gets without asking first.
pub fn ram_limit_gib(total: u64) -> u64 {
    total / 2
}

/// The global git config file and its contents, when the host has one.
/// `$GIT_CONFIG_GLOBAL` wins, then `~/.gitconfig`, then the XDG config.
pub fn git_global_config() -> Option<(PathBuf, String)> {
    if let Some(path) = std::env::var_os("GIT_CONFIG_GLOBAL") {
        // like git: an explicit path wins, there is no fallback
        let path = PathBuf::from(path);
        return std::fs::read_to_string(&path).ok().map(|text| (path, text));
    }
    let home = std::env::var_os("HOME").map(PathBuf::from)?;
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    read_first_config(&git_config_candidates(&home, xdg.as_deref()))
}

/// Where git looks for the global config, in order.
pub fn git_config_candidates(home: &Path, xdg: Option<&Path>) -> Vec<PathBuf> {
    let xdg_config = match xdg {
        Some(xdg) => xdg.join("git").join("config"),
        None => home.join(".config").join("git").join("config"),
    };
    vec![home.join(".gitconfig"), xdg_config]
}

/// First readable file wins; unreadable ones are skipped.
fn read_first_config(paths: &[PathBuf]) -> Option<(PathBuf, String)> {
    for path in paths {
        if !path.is_file() {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(path) {
            return Some((path.clone(), text));
        }
    }
    None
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
    fn git_config_candidates_follow_git() {
        let home = Path::new("/home/me");
        assert_eq!(
            git_config_candidates(home, Some(Path::new("/xdg"))),
            vec![
                PathBuf::from("/home/me/.gitconfig"),
                PathBuf::from("/xdg/git/config"),
            ]
        );
        assert_eq!(
            git_config_candidates(home, None)[1],
            PathBuf::from("/home/me/.config/git/config")
        );
    }

    #[test]
    fn reads_the_first_existing_git_config() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-gitconfig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let xdg = dir.join("xdg");
        std::fs::create_dir_all(xdg.join("git")).unwrap();
        let paths = git_config_candidates(&dir, Some(&xdg));

        assert_eq!(read_first_config(&paths), None);

        std::fs::write(&paths[1], "[user]\n\tname = XDG\n").unwrap();
        assert_eq!(
            read_first_config(&paths),
            Some((paths[1].clone(), "[user]\n\tname = XDG\n".into()))
        );

        // ~/.gitconfig wins over the XDG one
        std::fs::write(&paths[0], "[user]\n\tname = Home\n").unwrap();
        assert_eq!(read_first_config(&paths).unwrap().0, paths[0]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
