//! Facts about the host machine, read without extra dependencies.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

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

/// Where the host keeps its OpenSSH files (`~/.ssh`'s parent).
pub fn ssh_home() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|home| !home.as_os_str().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Folder where silicon-box keeps the SSH keys it created.
pub fn ssh_library_dir() -> PathBuf {
    let home = ssh_home();
    let xdg = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    ssh_library_dir_for(&home, xdg.as_deref())
}

/// Pure version of [`ssh_library_dir`], matching the data folder used by
/// the ISO cache and the VM defaults.
pub fn ssh_library_dir_for(home: &Path, xdg: Option<&Path>) -> PathBuf {
    let base = xdg
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local").join("share"));
    base.join("silicon-box").join("ssh")
}

/// Where an SSH key came from: the user's `~/.ssh` or our managed library.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshKeySource {
    Host,
    Managed,
}

impl SshKeySource {
    pub fn label(self) -> &'static str {
        match self {
            SshKeySource::Host => "this machine",
            SshKeySource::Managed => "silicon-box",
        }
    }
}

/// One private key that can be copied into a VM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKeyEntry {
    /// file name of the private key (`id_ed25519`, `id_rsa`, ...)
    pub name: String,
    pub path: PathBuf,
    pub public_path: Option<PathBuf>,
    /// comment from the matching `.pub`, when readable
    pub comment: Option<String>,
    pub source: SshKeySource,
}

/// Contents read from a selected key pair, ready to be embedded in a
/// generated install or edit script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshKeyMaterial {
    pub name: String,
    pub private: String,
    pub public: Option<String>,
}

/// Find the host's private keys (`~/.ssh` plus `IdentityFile` entries from
/// `~/.ssh/config`) and the keys kept in the silicon-box library.
pub fn discover_ssh_keys(home: &Path, library: &Path) -> Vec<SshKeyEntry> {
    let ssh_dir = home.join(".ssh");
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(entries) = fs::read_dir(&ssh_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                candidates.push(path);
            }
        }
    }
    if let Ok(config) = fs::read_to_string(ssh_dir.join("config")) {
        candidates.extend(parse_identity_files(&config, home));
    }
    candidates.sort();
    candidates.dedup();

    let mut keys: Vec<SshKeyEntry> = candidates
        .into_iter()
        .filter(|path| !is_pub_file(path))
        .filter_map(|path| entry_for(path, SshKeySource::Host))
        .collect();
    keys.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));

    let mut dirs: Vec<PathBuf> = fs::read_dir(library)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    dirs.sort();
    let mut managed: Vec<SshKeyEntry> = Vec::new();
    for dir in dirs {
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| path.is_file())
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        for path in files.into_iter().filter(|path| !is_pub_file(path)) {
            if let Some(entry) = entry_for(path, SshKeySource::Managed) {
                managed.push(entry);
            }
        }
    }
    managed.sort_by(|a, b| a.name.cmp(&b.name).then(a.path.cmp(&b.path)));
    keys.extend(managed);
    keys
}

/// Parse `IdentityFile` lines out of an OpenSSH client config. Relative
/// paths and `~/` are resolved against the home folder.
pub fn parse_identity_files(text: &str, home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // OpenSSH accepts both `IdentityFile path` and `IdentityFile=path`.
        let (keyword, rest) = if let Some((before, after)) = line.split_once('=') {
            if before.trim().eq_ignore_ascii_case("identityfile") {
                ("identityfile", after.trim_start())
            } else {
                let keyword = line.split_whitespace().next().unwrap_or("");
                (keyword, line[keyword.len()..].trim_start())
            }
        } else {
            let keyword = line.split_whitespace().next().unwrap_or("");
            (keyword, line[keyword.len()..].trim_start())
        };
        if !keyword.eq_ignore_ascii_case("identityfile") {
            continue;
        }
        // split_whitespace broke quoted paths with spaces, so parse the rest
        // of the line directly after the keyword.
        let rest = rest.trim_start_matches('=').trim_start();
        let raw = if let Some(rest) = rest.strip_prefix('"') {
            rest.split('"').next().unwrap_or("").to_string()
        } else if let Some(rest) = rest.strip_prefix('\'') {
            rest.split('\'').next().unwrap_or("").to_string()
        } else {
            rest.split_whitespace().next().unwrap_or("").to_string()
        };
        let raw = raw.as_str();
        if raw.is_empty() {
            continue;
        }
        let path = match raw.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None if raw == "~" => home.to_path_buf(),
            None => {
                let path = PathBuf::from(raw);
                if path.is_absolute() {
                    path
                } else {
                    home.join(path)
                }
            }
        };
        out.push(path);
    }
    out
}

fn is_pub_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(".pub"))
}

fn sibling_pub(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default();
    path.with_file_name(format!("{name}.pub"))
}

fn entry_for(path: PathBuf, source: SshKeySource) -> Option<SshKeyEntry> {
    let name = path.file_name()?.to_str()?.to_string();
    if name.starts_with('.') || name.chars().any(char::is_control) {
        return None;
    }
    if !looks_like_private_key_file(&path) {
        return None;
    }
    let pub_path = sibling_pub(&path);
    let public_path = pub_path.is_file().then_some(pub_path);
    let comment = public_path
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| public_key_comment(&text));
    Some(SshKeyEntry {
        name,
        path,
        public_path,
        comment,
        source,
    })
}

fn looks_like_private_key_file(path: &Path) -> bool {
    fs::read_to_string(path)
        .map(|text| looks_like_private_key_text(&text))
        .unwrap_or(false)
}

/// A private key starts with a PEM/OpenSSH `-----BEGIN ... PRIVATE KEY-----`.
pub fn looks_like_private_key_text(text: &str) -> bool {
    let Some(first) = text.lines().next() else {
        return false;
    };
    let first = first.trim();
    first.starts_with("-----BEGIN ") && first.contains("PRIVATE KEY")
}

fn public_key_comment(text: &str) -> Option<String> {
    let line = text.lines().find(|line| !line.trim().is_empty())?;
    let comment: Vec<&str> = line.split_whitespace().skip(2).collect();
    if comment.is_empty() {
        None
    } else {
        Some(comment.join(" "))
    }
}

/// Read a selected key pair. The private key must look like an SSH private
/// key; the public key is only included when its `.pub` file is readable.
pub fn read_ssh_key(entry: &SshKeyEntry) -> Result<SshKeyMaterial, String> {
    let private = fs::read_to_string(&entry.path)
        .map_err(|err| format!("Could not read SSH key {}: {err}", entry.path.display()))?;
    if !looks_like_private_key_text(&private) {
        return Err(format!(
            "{} does not look like an SSH private key.",
            entry.path.display()
        ));
    }
    let public = entry
        .public_path
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .filter(|text| !text.trim().is_empty());
    if contains_reserved_delimiter(&private)
        || public.as_deref().is_some_and(contains_reserved_delimiter)
    {
        return Err(format!(
            "{} contains a line reserved by the generated scripts.",
            entry.path.display()
        ));
    }
    Ok(SshKeyMaterial {
        name: entry.name.clone(),
        private,
        public,
    })
}

fn contains_reserved_delimiter(text: &str) -> bool {
    text.lines().any(|line| {
        matches!(
            line.trim(),
            "SILICONBOX_GUEST_EOF" | "SILICONBOX_TARGET_EOF" | "SILICONBOX_DRIVER_EOF"
        )
    })
}

/// Generate a new ed25519 key in the managed library with the host's
/// `ssh-keygen`.
pub fn create_ssh_key(library: &Path) -> Result<SshKeyEntry, String> {
    create_ssh_key_with(library, "ssh-keygen")
}

/// Testable variant of [`create_ssh_key`] with an explicit ssh-keygen.
pub fn create_ssh_key_with(library: &Path, program: &str) -> Result<SshKeyEntry, String> {
    fs::create_dir_all(library)
        .map_err(|err| format!("Could not create {}: {err}", library.display()))?;
    set_mode(library, 0o700);
    let mut dir = None;
    for n in 1..=10_000 {
        let candidate = library.join(format!("key-{n}"));
        if !candidate.exists() {
            dir = Some(candidate);
            break;
        }
    }
    let dir = dir.ok_or_else(|| "Could not pick a free key folder.".to_string())?;
    fs::create_dir(&dir).map_err(|err| format!("Could not create {}: {err}", dir.display()))?;
    set_mode(&dir, 0o700);
    let key_path = dir.join("id_ed25519");
    let output = Command::new(program)
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "silicon-box", "-f"])
        .arg(&key_path)
        .output();
    let output = match output {
        Ok(output) => output,
        Err(err) => {
            let _ = fs::remove_dir_all(&dir);
            return Err(if err.kind() == std::io::ErrorKind::NotFound {
                format!("{program} is not installed - install OpenSSH to create an SSH key.")
            } else {
                format!("Could not run {program}: {err}")
            });
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let _ = fs::remove_dir_all(&dir);
        return Err(if stderr.is_empty() {
            format!("{program} failed to create the SSH key.")
        } else {
            format!("{program} failed: {stderr}")
        });
    }
    if !key_path.is_file() {
        let _ = fs::remove_dir_all(&dir);
        return Err(format!(
            "{program} did not create the SSH key at {}.",
            key_path.display()
        ));
    }
    set_mode(&key_path, 0o600);
    let pub_path = sibling_pub(&key_path);
    let public_path = if pub_path.is_file() {
        set_mode(&pub_path, 0o644);
        Some(pub_path)
    } else {
        None
    };
    let comment = public_path
        .as_ref()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|text| public_key_comment(&text));
    Ok(SshKeyEntry {
        name: "id_ed25519".into(),
        path: key_path,
        public_path,
        comment,
        source: SshKeySource::Managed,
    })
}

fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// Display a path with the home folder shortened to `~`.
pub fn display_path(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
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

    fn temp_home(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-host-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".ssh")).unwrap();
        dir
    }

    fn write_key(home: &Path, name: &str, comment: &str) -> PathBuf {
        let path = home.join(".ssh").join(name);
        std::fs::write(
            &path,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nAAAA\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();
        std::fs::write(
            home.join(".ssh").join(format!("{name}.pub")),
            format!("ssh-ed25519 AAAAC3Nza {comment}\n"),
        )
        .unwrap();
        path
    }

    #[test]
    fn discovers_host_and_managed_keys() {
        let home = temp_home("discover");
        let library = home.join("library");
        std::fs::create_dir_all(library.join("key-1")).unwrap();
        write_key(&home, "id_ed25519", "me@laptop");
        // non-key files are ignored
        std::fs::write(home.join(".ssh").join("known_hosts"), "host key").unwrap();
        std::fs::write(
            home.join(".ssh").join("config"),
            "Host *\n  IdentityFile ~/custom/key\n",
        )
        .unwrap();
        let custom = home.join("custom").join("key");
        std::fs::create_dir_all(custom.parent().unwrap()).unwrap();
        std::fs::write(
            &custom,
            "-----BEGIN RSA PRIVATE KEY-----\nBBBB\n-----END RSA PRIVATE KEY-----\n",
        )
        .unwrap();
        std::fs::write(
            library.join("key-1").join("id_ed25519"),
            "-----BEGIN OPENSSH PRIVATE KEY-----\nCCCC\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();

        let keys = discover_ssh_keys(&home, &library);
        let names: Vec<(&str, SshKeySource)> = keys
            .iter()
            .map(|key| (key.name.as_str(), key.source))
            .collect();
        assert_eq!(
            names,
            vec![
                ("id_ed25519", SshKeySource::Host),
                ("key", SshKeySource::Host),
                ("id_ed25519", SshKeySource::Managed),
            ]
        );
        assert_eq!(keys[0].comment.as_deref(), Some("me@laptop"));
        assert!(keys[0].public_path.is_some());
        assert!(keys[1].public_path.is_none());

        let material = read_ssh_key(&keys[0]).unwrap();
        assert_eq!(material.name, "id_ed25519");
        assert!(material.private.contains("PRIVATE KEY"));
        assert!(material.public.as_deref().unwrap().contains("me@laptop"));
        assert!(read_ssh_key(&keys[1]).unwrap().public.is_none());

        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn parses_identity_files_and_paths() {
        let home = Path::new("/home/me");
        let config = "# comment\nHost *\n  IdentityFile ~/.ssh/id_rsa\n  IdentityFile \"/keys/my key\"\n  IdentityFile rel/key\n  IdentityFile=~/.ssh/id_eq\n  IdentityFile = /abs/eq\n  User bob\n";
        assert_eq!(
            parse_identity_files(config, home),
            vec![
                PathBuf::from("/home/me/.ssh/id_rsa"),
                PathBuf::from("/keys/my key"),
                PathBuf::from("/home/me/rel/key"),
                PathBuf::from("/home/me/.ssh/id_eq"),
                PathBuf::from("/abs/eq"),
            ]
        );
        assert_eq!(
            ssh_library_dir_for(home, Some(Path::new("/xdg"))),
            PathBuf::from("/xdg/silicon-box/ssh")
        );
        assert_eq!(
            ssh_library_dir_for(home, None),
            PathBuf::from("/home/me/.local/share/silicon-box/ssh")
        );
        assert_eq!(
            display_path(&home.join(".ssh/id_rsa"), home),
            "~/.ssh/id_rsa"
        );
        assert_eq!(display_path(Path::new("/etc/key"), home), "/etc/key");
    }

    #[test]
    fn rejects_non_keys_and_reserved_lines() {
        let home = temp_home("reject");
        let junk = home.join(".ssh").join("junk");
        std::fs::write(&junk, "not a key").unwrap();
        let entry = SshKeyEntry {
            name: "junk".into(),
            path: junk,
            public_path: None,
            comment: None,
            source: SshKeySource::Host,
        };
        assert!(read_ssh_key(&entry).unwrap_err().contains("does not look"));

        let reserved = home.join(".ssh").join("odd");
        std::fs::write(
            &reserved,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nSILICONBOX_GUEST_EOF\n-----END OPENSSH PRIVATE KEY-----\n",
        )
        .unwrap();
        let entry = SshKeyEntry {
            name: "odd".into(),
            path: reserved,
            public_path: None,
            comment: None,
            source: SshKeySource::Host,
        };
        assert!(read_ssh_key(&entry).unwrap_err().contains("reserved"));
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn creates_a_managed_key_with_ssh_keygen() {
        let home = temp_home("create");
        let library = home.join("library");
        let fake = home.join("fake-keygen.sh");
        std::fs::write(
            &fake,
            "#!/bin/sh\nfor last in \"$@\"; do :; done\nprintf '-----BEGIN OPENSSH PRIVATE KEY-----\\nAAAA\\n-----END OPENSSH PRIVATE KEY-----\\n' > \"$last\"\nprintf 'ssh-ed25519 AAAA silicon-box\\n' > \"$last.pub\"\n",
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let first = create_ssh_key_with(&library, &fake.display().to_string()).unwrap();
        assert_eq!(first.name, "id_ed25519");
        assert_eq!(first.source, SshKeySource::Managed);
        assert_eq!(first.comment.as_deref(), Some("silicon-box"));
        assert!(first.path.ends_with("key-1/id_ed25519"));
        let second = create_ssh_key_with(&library, &fake.display().to_string()).unwrap();
        assert!(second.path.ends_with("key-2/id_ed25519"));
        let mode = |path: &Path| {
            use std::os::unix::fs::PermissionsExt;
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777
        };
        assert_eq!(mode(&first.path), 0o600);
        assert_eq!(mode(first.public_path.as_ref().unwrap()), 0o644);
        assert_eq!(mode(&library), 0o700);

        // failing program is reported and cleaned up
        let failing = home.join("bad-keygen.sh");
        std::fs::write(&failing, "#!/bin/sh\necho boom >&2\nexit 1\n").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&failing, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let err = create_ssh_key_with(&library, &failing.display().to_string()).unwrap_err();
        assert!(err.contains("boom"));
        assert!(!library.join("key-3").exists());

        let err = create_ssh_key_with(&library, "/nonexistent/ssh-keygen").unwrap_err();
        assert!(err.contains("not installed"));

        std::fs::remove_dir_all(&home).unwrap();
    }
}
