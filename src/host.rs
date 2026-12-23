//! Facts about the host machine, read without extra dependencies.

use std::path::{Path, PathBuf};

/// Total physical RAM in GiB, or `None` when it cannot be detected.
pub fn total_ram_gib() -> Option<u64> {
    crate::platform::ram_gib()
}

/// Free space in GiB on the filesystem holding `path`, or `None` when it
/// cannot be detected (walks up to the nearest existing ancestor).
pub fn free_disk_gib(path: &Path) -> Option<u64> {
    crate::platform::free_disk_gib(path)
}

/// Half of the host RAM: the most a VM gets without asking first.
pub fn ram_limit_gib(total: u64) -> u64 {
    total / 2
}

/// The global git config file and its contents, when the host has one.
/// `$GIT_CONFIG_GLOBAL` wins, then the platform's usual locations.
pub fn git_global_config() -> Option<(PathBuf, String)> {
    if let Some(path) = std::env::var_os("GIT_CONFIG_GLOBAL") {
        // like git: an explicit path wins, there is no fallback
        let path = PathBuf::from(path);
        return std::fs::read_to_string(&path).ok().map(|text| (path, text));
    }
    let home = crate::platform::home()?;
    let env = crate::platform::Env::from_process();
    let candidates = crate::platform::git_config_candidates(
        crate::platform::os(),
        &home,
        env.xdg_config.as_deref(),
        env.appdata.as_deref(),
    );
    read_first_config(&candidates)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_is_half() {
        assert_eq!(ram_limit_gib(16), 8);
        assert_eq!(ram_limit_gib(12), 6);
        assert_eq!(ram_limit_gib(7), 3);
    }

    #[test]
    fn reads_the_first_existing_git_config() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-gitconfig-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let xdg = dir.join("xdg");
        std::fs::create_dir_all(xdg.join("git")).unwrap();
        let paths = crate::platform::git_config_candidates(
            crate::platform::HostOs::Linux,
            &dir,
            Some(&xdg),
            None,
        );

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
