//! App updates: GitHub release checks, downloads, checksums and install plans.
//!
//! Network access goes through `curl` (already required by silicon-box) and
//! the pure parsing/selection helpers stay independent of the filesystem so
//! they are easy to test.

use std::{
    cmp::Ordering,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::Value;

pub mod install;

pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/YuseiRun/silicon-box/releases/latest";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq)]
enum Pre {
    Num(u64),
    Text(String),
}

/// Minimal semantic version with prerelease precedence (build metadata is
/// ignored, as in SemVer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<Pre>,
}

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text
            .strip_prefix('v')
            .or_else(|| text.strip_prefix('V'))
            .unwrap_or(text);
        let text = match text.split_once('+') {
            Some((core, build)) => {
                if build.is_empty()
                    || !build
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
                {
                    return None;
                }
                core
            }
            None => text,
        };
        let (core, pre) = match text.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (text, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => {
                if pre.is_empty() {
                    return None;
                }
                let mut items = Vec::new();
                for part in pre.split('.') {
                    if part.is_empty()
                        || !part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    {
                        return None;
                    }
                    if part.chars().all(|c| c.is_ascii_digit()) {
                        items.push(Pre::Num(part.parse().ok()?));
                    } else {
                        items.push(Pre::Text(part.to_string()));
                    }
                }
                items
            }
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    pub fn is_newer_than(&self, other: &Self) -> bool {
        self.cmp_semver(other) == Ordering::Greater
    }

    fn cmp_semver(&self, other: &Self) -> Ordering {
        let core =
            (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch));
        if core != Ordering::Equal {
            return core;
        }
        match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (left, right) in self.pre.iter().zip(&other.pre) {
                    let order = match (left, right) {
                        (Pre::Num(a), Pre::Num(b)) => a.cmp(b),
                        (Pre::Num(_), Pre::Text(_)) => Ordering::Less,
                        (Pre::Text(_), Pre::Num(_)) => Ordering::Greater,
                        (Pre::Text(a), Pre::Text(b)) => a.cmp(b),
                    };
                    if order != Ordering::Equal {
                        return order;
                    }
                }
                self.pre.len().cmp(&other.pre.len())
            }
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.pre.is_empty() {
            write!(f, "-")?;
            for (index, part) in self.pre.iter().enumerate() {
                if index > 0 {
                    write!(f, ".")?;
                }
                match part {
                    Pre::Num(value) => write!(f, "{value}")?,
                    Pre::Text(value) => write!(f, "{value}")?,
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Os::Macos
        } else if cfg!(target_os = "windows") {
            Os::Windows
        } else {
            Os::Linux
        }
    }
}

/// Where the running copy lives and what kind of release updates it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub os: Os,
    pub arch: String,
    pub exe: PathBuf,
    /// Bundle directory (the one containing the wrapper script), if any.
    pub bundle: Option<PathBuf>,
}

impl Target {
    pub fn current() -> Self {
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("silicon-box"));
        let os = Os::current();
        let arch = normalize_arch(os, std::env::consts::ARCH)
            .unwrap_or(std::env::consts::ARCH)
            .to_string();
        let bundle = detect_bundle(&exe);
        Self {
            os,
            arch,
            exe,
            bundle,
        }
    }
}

/// GitHub release asset naming used by the build scripts.
pub fn normalize_arch(os: Os, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        (Os::Linux | Os::Windows, "x86_64" | "amd64") => Some("x86_64"),
        (Os::Linux, "aarch64" | "arm64") => Some("aarch64"),
        (Os::Macos, "x86_64" | "amd64") => Some("x86_64"),
        (Os::Macos, "aarch64" | "arm64") => Some("arm64"),
        (Os::Windows, "aarch64" | "arm64") => Some("aarch64"),
        _ => None,
    }
}

pub fn detect_bundle(exe: &Path) -> Option<PathBuf> {
    if exe.file_name()? != "silicon-box" {
        return None;
    }
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let root = bin.parent()?;
    let wrapper = root.join("silicon-box");
    let is_wrapper = wrapper.is_file()
        && fs::read_to_string(&wrapper)
            .map(|text| text.contains("bin/silicon-box"))
            .unwrap_or(false);
    is_wrapper.then(|| root.to_path_buf())
}

pub fn asset_name(target: &Target) -> Option<String> {
    if target.bundle.is_some() {
        return (target.os == Os::Linux).then(|| "silicon-box-linux-full.tar.gz".to_string());
    }
    match target.os {
        Os::Linux => Some(format!("silicon-box-linux-{}", target.arch)),
        Os::Macos => Some(format!("silicon-box-macos-{}", target.arch)),
        Os::Windows => Some(format!("silicon-box-windows-{}.exe", target.arch)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    pub url: String,
    pub assets: Vec<Asset>,
}

pub fn parse_release(text: &str) -> Result<Release, String> {
    let value: Value =
        serde_json::from_str(text).map_err(|err| format!("GitHub returned invalid JSON: {err}"))?;
    if value.get("draft").and_then(Value::as_bool) == Some(true) {
        return Err("the latest GitHub release is a draft".into());
    }
    if value.get("prerelease").and_then(Value::as_bool) == Some(true) {
        return Err("the latest GitHub release is a prerelease".into());
    }
    let tag = value
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "GitHub release is missing tag_name".to_string())?
        .to_string();
    let version = Version::parse(&tag).ok_or_else(|| format!("unsupported release tag {tag:?}"))?;
    let url = value
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut assets = Vec::new();
    if let Some(items) = value.get("assets").and_then(Value::as_array) {
        for item in items {
            let name = match item.get("name").and_then(Value::as_str) {
                Some(name) => name,
                None => continue,
            };
            let url = match item.get("browser_download_url").and_then(Value::as_str) {
                Some(url) => url,
                None => continue,
            };
            let size = item.get("size").and_then(Value::as_u64).unwrap_or(0);
            assets.push(Asset {
                name: name.to_string(),
                url: url.to_string(),
                size,
            });
        }
    }
    Ok(Release {
        version,
        tag,
        url,
        assets,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub tag: String,
    pub release_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksum_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheck {
    UpToDate {
        latest: Option<Version>,
    },
    Install(Update),
    Manual {
        version: Version,
        url: String,
        reason: String,
    },
}

fn safe_asset_name(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && name != "." && name != ".."
}

pub fn check_release(current: &Version, release: &Release, target: &Target) -> UpdateCheck {
    if !release.version.is_newer_than(current) {
        return UpdateCheck::UpToDate {
            latest: Some(release.version.clone()),
        };
    }
    let Some(name) = asset_name(target) else {
        return UpdateCheck::Manual {
            version: release.version.clone(),
            url: release.url.clone(),
            reason: "this install layout cannot be updated automatically".into(),
        };
    };
    if !safe_asset_name(&name) {
        return UpdateCheck::Manual {
            version: release.version.clone(),
            url: release.url.clone(),
            reason: "the release has an unsafe asset name".into(),
        };
    }
    let Some(asset) = release.assets.iter().find(|asset| asset.name == name) else {
        return UpdateCheck::Manual {
            version: release.version.clone(),
            url: release.url.clone(),
            reason: format!("release {name} is not published for this platform yet"),
        };
    };
    let checksum_name = format!("{name}.sha256");
    let Some(checksum) = release
        .assets
        .iter()
        .find(|asset| asset.name == checksum_name)
    else {
        return UpdateCheck::Manual {
            version: release.version.clone(),
            url: release.url.clone(),
            reason: format!("release {name} has no checksum yet"),
        };
    };
    UpdateCheck::Install(Update {
        version: release.version.clone(),
        tag: release.tag.clone(),
        release_url: release.url.clone(),
        asset_name: name,
        asset_url: asset.url.clone(),
        asset_size: asset.size,
        checksum_url: checksum.url.clone(),
    })
}

#[derive(Clone, Debug)]
pub struct StagedUpdate {
    pub update: Update,
    pub file: PathBuf,
    pub temp_dir: PathBuf,
    pub target: Target,
}

#[derive(Debug)]
pub enum DownloadEvent {
    Progress { downloaded: u64, total: u64 },
    Verifying,
    Done(Box<Result<StagedUpdate, String>>),
}

fn curl_fetch(program: &str, url: &str) -> Result<String, String> {
    let user_agent = format!("silicon-box/{CURRENT_VERSION}");
    let out = Command::new(program)
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "20",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: {user_agent}"),
            url,
        ])
        .output()
        .map_err(|err| format!("curl is not available: {err}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        return Err(if err.is_empty() {
            format!("request failed ({})", out.status)
        } else {
            err.to_string()
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

/// Ask GitHub for the latest release and decide whether it can update this
/// copy. `program` is normally `curl`; tests pass a fake script.
pub fn check_for_update(
    program: &str,
    current: &Version,
    target: &Target,
) -> Result<UpdateCheck, String> {
    let json = curl_fetch(program, LATEST_RELEASE_URL)?;
    let release = parse_release(&json)?;
    Ok(check_release(current, &release, target))
}

pub fn parse_checksum(text: &str, asset: &str) -> Option<String> {
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let name = parts.next().map(|name| name.trim_start_matches('*'));
        if name.is_some_and(|name| name != asset) {
            continue;
        }
        return Some(hash.to_ascii_lowercase());
    }
    None
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|err| format!("open {}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("read {}: {err}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

pub fn verify_checksum(path: &Path, expected: &str) -> Result<(), String> {
    let actual = sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err("checksum mismatch - the download was damaged or replaced".into())
    }
}

fn download_file(
    program: &str,
    url: &str,
    dest: &Path,
    total: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let mut child = Command::new(program)
        .args([
            "-fL",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "10",
            "--speed-time",
            "30",
            "--speed-limit",
            "1024",
            url,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("could not start curl: {err}"))?;
    let mut stdout = child.stdout.take().ok_or("curl has no stdout")?;
    let mut file =
        fs::File::create(dest).map_err(|err| format!("create {}: {err}", dest.display()))?;
    let mut downloaded = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    progress(0, total);
    loop {
        if cancel.load(AtomicOrdering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(dest);
            return Err("Update cancelled.".into());
        }
        let read = stdout
            .read(&mut buffer)
            .map_err(|err| format!("read download: {err}"))?;
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])
            .map_err(|err| format!("write {}: {err}", dest.display()))?;
        downloaded += read as u64;
        progress(downloaded, total);
    }
    drop(stdout);
    let out = child
        .wait_with_output()
        .map_err(|err| format!("curl failed: {err}"))?;
    if !out.status.success() {
        let _ = fs::remove_file(dest);
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        return Err(if err.is_empty() {
            format!("download failed ({})", out.status)
        } else {
            format!("download failed: {err}")
        });
    }
    Ok(())
}

fn unique_work_dir(root: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_nanos())
        .unwrap_or_default();
    let dir = root.join(format!("silicon-box-update-{}-{stamp}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    dir
}

/// Download the asset and its checksum, verify the bytes, and return the file
/// ready for installation. `work_root` is normally the OS temp directory.
#[allow(clippy::too_many_arguments)]
pub fn download_update(
    program: &str,
    work_root: &Path,
    update: &Update,
    target: &Target,
    cancel: Arc<AtomicBool>,
    tx: std::sync::mpsc::Sender<DownloadEvent>,
) {
    let temp_dir = unique_work_dir(work_root);
    let result = (|| -> Result<StagedUpdate, String> {
        fs::create_dir_all(&temp_dir).map_err(|err| format!("create update folder: {err}"))?;
        let dest = temp_dir.join(&update.asset_name);
        let _ = tx.send(DownloadEvent::Progress {
            downloaded: 0,
            total: update.asset_size,
        });
        download_file(
            program,
            &update.asset_url,
            &dest,
            update.asset_size,
            &cancel,
            &mut |downloaded, total| {
                let _ = tx.send(DownloadEvent::Progress { downloaded, total });
            },
        )?;
        let _ = tx.send(DownloadEvent::Verifying);
        let checksum_text = curl_fetch(program, &update.checksum_url)?;
        let expected = parse_checksum(&checksum_text, &update.asset_name)
            .ok_or_else(|| "release checksum file is empty or names another file".to_string())?;
        verify_checksum(&dest, &expected)?;
        Ok(StagedUpdate {
            update: update.clone(),
            file: dest,
            temp_dir: temp_dir.clone(),
            target: target.clone(),
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&temp_dir);
    }
    let _ = tx.send(DownloadEvent::Done(Box::new(result)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(os: Os, arch: &str) -> Target {
        Target {
            os,
            arch: arch.to_string(),
            exe: PathBuf::from("/opt/silicon-box"),
            bundle: None,
        }
    }

    fn release(version: &str, assets: &[(&str, &str)]) -> Release {
        Release {
            version: Version::parse(version).unwrap(),
            tag: format!("v{version}"),
            url: "https://github.com/YuseiRun/silicon-box/releases/tag/v9.9.9".into(),
            assets: assets
                .iter()
                .map(|(name, url)| Asset {
                    name: (*name).into(),
                    url: (*url).into(),
                    size: 42,
                })
                .collect(),
        }
    }

    #[test]
    fn versions_follow_semver_order() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("0.1.4").is_newer_than(&v("0.1.3")));
        assert!(v("0.2.0").is_newer_than(&v("0.1.99")));
        assert!(v("1.0.0").is_newer_than(&v("0.9.9")));
        assert!(!v("0.1.3").is_newer_than(&v("0.1.3")));
        assert!(v("0.1.3").is_newer_than(&v("0.1.3-rc.1")));
        assert!(v("0.1.3-rc.2").is_newer_than(&v("0.1.3-rc.1")));
        assert!(v("0.1.3-rc.10").is_newer_than(&v("0.1.3-rc.2")));
        assert!(v("0.1.3-beta").is_newer_than(&v("0.1.3-alpha")));
        assert_eq!(v("v0.1.3+build").to_string(), "0.1.3");
        assert_eq!(
            Version::parse("0.1.3-rc.1").unwrap().to_string(),
            "0.1.3-rc.1"
        );
        // numeric pre identifiers sort below textual ones
        assert!(v("0.1.0-beta").is_newer_than(&v("0.1.0-1")));
    }

    #[test]
    fn invalid_versions_are_rejected() {
        for bad in [
            "",
            "v",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "1.2.3-",
            "1.2.3-a..b",
            "1.2.3+",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
        assert_eq!(Version::parse("  V1.2.3  ").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn asset_names_match_release_artifacts() {
        assert_eq!(
            asset_name(&target(Os::Linux, "x86_64")).unwrap(),
            "silicon-box-linux-x86_64"
        );
        assert_eq!(
            asset_name(&target(Os::Linux, "aarch64")).unwrap(),
            "silicon-box-linux-aarch64"
        );
        assert_eq!(
            asset_name(&target(Os::Macos, "arm64")).unwrap(),
            "silicon-box-macos-arm64"
        );
        assert_eq!(
            asset_name(&target(Os::Macos, "x86_64")).unwrap(),
            "silicon-box-macos-x86_64"
        );
        assert_eq!(
            asset_name(&target(Os::Windows, "x86_64")).unwrap(),
            "silicon-box-windows-x86_64.exe"
        );
        let mut bundle = target(Os::Linux, "x86_64");
        bundle.bundle = Some(PathBuf::from("/opt/silicon-box-linux-full"));
        assert_eq!(
            asset_name(&bundle).unwrap(),
            "silicon-box-linux-full.tar.gz"
        );
        let mut mac_bundle = target(Os::Macos, "arm64");
        mac_bundle.bundle = Some(PathBuf::from("/Applications/box"));
        assert_eq!(asset_name(&mac_bundle), None);
    }

    #[test]
    fn architectures_are_normalized_per_platform() {
        assert_eq!(normalize_arch(Os::Linux, "amd64"), Some("x86_64"));
        assert_eq!(normalize_arch(Os::Linux, "arm64"), Some("aarch64"));
        assert_eq!(normalize_arch(Os::Macos, "aarch64"), Some("arm64"));
        assert_eq!(normalize_arch(Os::Windows, "x86_64"), Some("x86_64"));
        assert_eq!(normalize_arch(Os::Macos, "riscv64"), None);
    }

    #[test]
    fn parses_github_release_json() {
        let json = r#"{
          "tag_name": "v0.1.4", "html_url": "https://example/release",
          "draft": false, "prerelease": false,
          "assets": [
            {"name": "silicon-box-linux-x86_64", "browser_download_url": "https://example/bin", "size": 123},
            {"name": "silicon-box-linux-x86_64.sha256", "browser_download_url": "https://example/sum", "size": 80}
          ]
        }"#;
        let release = parse_release(json).unwrap();
        assert_eq!(release.version.to_string(), "0.1.4");
        assert_eq!(release.tag, "v0.1.4");
        assert_eq!(release.url, "https://example/release");
        assert_eq!(release.assets.len(), 2);
        assert_eq!(release.assets[0].size, 123);

        assert!(
            parse_release("not json")
                .unwrap_err()
                .contains("invalid JSON")
        );
        assert!(
            parse_release(r#"{"tag_name":"nightly"}"#)
                .unwrap_err()
                .contains("tag")
        );
        assert!(
            parse_release(r#"{"tag_name":"v0.1.4","draft":true}"#)
                .unwrap_err()
                .contains("draft")
        );
        assert!(
            parse_release(r#"{"tag_name":"v0.1.4","prerelease":true}"#)
                .unwrap_err()
                .contains("prerelease")
        );
        assert!(parse_release("{}").unwrap_err().contains("tag_name"));
        assert!(
            parse_release(r#"{"tag_name":"v0.1.4"}"#)
                .unwrap()
                .assets
                .is_empty()
        );
    }

    #[test]
    fn update_requires_matching_asset_and_checksum() {
        let current = Version::parse("0.1.3").unwrap();
        let t = target(Os::Linux, "x86_64");
        let assets = [
            ("silicon-box-linux-x86_64", "https://example/bin"),
            ("silicon-box-linux-x86_64.sha256", "https://example/sum"),
        ];
        match check_release(&current, &release("0.1.4", &assets), &t) {
            UpdateCheck::Install(update) => {
                assert_eq!(update.version.to_string(), "0.1.4");
                assert_eq!(update.asset_url, "https://example/bin");
                assert_eq!(update.checksum_url, "https://example/sum");
            }
            other => panic!("expected install, got {other:?}"),
        }

        // same or older version: no update
        assert!(matches!(
            check_release(&current, &release("0.1.3", &assets), &t),
            UpdateCheck::UpToDate { .. }
        ));
        assert!(matches!(
            check_release(&current, &release("0.1.2", &assets), &t),
            UpdateCheck::UpToDate { .. }
        ));

        // wrong architecture
        match check_release(
            &current,
            &release("0.1.4", &assets),
            &target(Os::Linux, "aarch64"),
        ) {
            UpdateCheck::Manual { reason, .. } => assert!(reason.contains("not published")),
            other => panic!("expected manual, got {other:?}"),
        }
        // missing checksum is never auto-installed
        match check_release(&current, &release("0.1.4", &assets[..1]), &t) {
            UpdateCheck::Manual { reason, .. } => assert!(reason.contains("checksum")),
            other => panic!("expected manual, got {other:?}"),
        }
        // unknown bundle layout
        let mut mac_bundle = target(Os::Macos, "arm64");
        mac_bundle.bundle = Some(PathBuf::from("/Applications/box"));
        match check_release(&current, &release("0.1.4", &assets), &mac_bundle) {
            UpdateCheck::Manual { reason, .. } => assert!(reason.contains("layout")),
            other => panic!("expected manual, got {other:?}"),
        }
    }

    #[test]
    fn detects_bundle_wrapper_layout() {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-bundle-detect-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let bin = dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("silicon-box");
        fs::write(&exe, "binary").unwrap();
        assert_eq!(detect_bundle(&exe), None);
        fs::write(
            dir.join("silicon-box"),
            "#!/bin/sh\nexec \"$HERE/bin/silicon-box\"\n",
        )
        .unwrap();
        assert_eq!(detect_bundle(&exe), Some(dir.clone()));

        // a normal installed binary is not a bundle
        let installed = dir.join("silicon-box");
        fs::write(&installed, "binary").unwrap();
        assert_eq!(detect_bundle(&installed), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn checksum_files_are_strict() {
        let hash = "a".repeat(64);
        assert_eq!(
            parse_checksum(&format!("{hash}  asset.bin\n"), "asset.bin"),
            Some(hash.clone())
        );
        assert_eq!(
            parse_checksum(&format!("{hash} *asset.bin\n"), "asset.bin"),
            Some(hash.clone())
        );
        assert_eq!(
            parse_checksum(&format!("{hash}\n"), "asset.bin"),
            Some(hash.clone())
        );
        assert_eq!(
            parse_checksum(&format!("{hash}  other.bin\n"), "asset.bin"),
            None
        );
        assert_eq!(parse_checksum("not a hash", "asset.bin"), None);
        assert_eq!(
            parse_checksum(&format!("{hash}  asset.bin\n"), "other.bin"),
            None
        );
        assert_eq!(
            parse_checksum(&format!("{}  asset.bin\n", "z".repeat(64)), "asset.bin"),
            None
        );
    }

    #[test]
    fn sha256_matches_known_vector_and_detects_mismatch() {
        let dir = std::env::temp_dir().join(format!("silicon-box-sha-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("test.txt");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert!(
            verify_checksum(
                &file,
                &"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                    .to_ascii_uppercase()
            )
            .is_ok()
        );
        assert!(
            verify_checksum(&file, &"0".repeat(64))
                .unwrap_err()
                .contains("mismatch")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    fn fake_curl(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-curl");
        let script = format!(
            "#!/bin/sh\nfor arg in \"$@\"; do last=\"$arg\"; done\ncase \"$last\" in\n*sha256*) printf '%s\\n' '{}' ;;\n*release*) cat <<'EOF'\n{body}\nEOF\n;;\n*) printf 'PAYLOAD' ;;\nesac\n",
            "ea36e4da4017000028db7794d946b152540d7c68bbdb6c60e999f1dce19a409b"
        );
        fs::write(&path, script).unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&path, perms).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn download_update_downloads_and_verifies() {
        use std::sync::mpsc;
        let dir = std::env::temp_dir().join(format!("silicon-box-dl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let curl = fake_curl(&dir, "{}");
        let update = Update {
            version: Version::parse("9.9.9").unwrap(),
            tag: "v9.9.9".into(),
            release_url: "https://example/release".into(),
            asset_name: "asset.bin".into(),
            asset_url: "https://example/asset.bin".into(),
            asset_size: 7,
            checksum_url: "https://example/asset.bin.sha256".into(),
        };
        let target = target(Os::Linux, "x86_64");
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        download_update(curl.to_str().unwrap(), &dir, &update, &target, cancel, tx);
        let mut staged = None;
        let mut saw_progress = false;
        let mut saw_verify = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                DownloadEvent::Progress { .. } => saw_progress = true,
                DownloadEvent::Verifying => saw_verify = true,
                DownloadEvent::Done(result) => staged = Some(result),
            }
        }
        assert!(saw_progress);
        assert!(saw_verify);
        let staged = staged.unwrap().unwrap();
        assert_eq!(fs::read(&staged.file).unwrap(), b"PAYLOAD");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_rejects_wrong_checksum() {
        use std::sync::mpsc;
        let dir = std::env::temp_dir().join(format!("silicon-box-dl-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            let curl = fake_curl(&dir, "{}");
            let update = Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "asset.bin".into(),
                asset_url: "https://example/asset.bin".into(),
                asset_size: 7,
                checksum_url: "https://example/asset.bin.sha256".into(),
            };
            // a checksum of all c's never matches the fake payload
            let bad = dir.join("bad-curl");
            let script = format!(
                "#!/bin/sh\nfor arg in \"$@\"; do last=\"$arg\"; done\ncase \"$last\" in\n*sha256*) printf '%s  asset.bin\\n' '{}' ;;\n*release*) printf '{{}}' ;;\n*) printf 'PAYLOAD' ;;\nesac\n",
                "c".repeat(64)
            );
            fs::write(&bad, script).unwrap();
            {
                use std::os::unix::fs::PermissionsExt;
                let mut p = fs::metadata(&bad).unwrap().permissions();
                p.set_mode(0o755);
                fs::set_permissions(&bad, p).unwrap();
            }
            let (tx, rx) = mpsc::channel();
            download_update(
                bad.to_str().unwrap(),
                &dir,
                &update,
                &target(Os::Linux, "x86_64"),
                Arc::new(AtomicBool::new(false)),
                tx,
            );
            let mut done = None;
            while let Ok(event) = rx.try_recv() {
                if let DownloadEvent::Done(result) = event {
                    done = Some(result);
                }
            }
            assert!(done.unwrap().unwrap_err().contains("mismatch"));
            assert!(curl.exists());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn build_scripts_and_asset_naming_agree() {
        // guard against renaming the updater's asset convention without the
        // build scripts
        let linux = include_str!("../build-scripts/build-linux.sh");
        assert!(linux.contains("silicon-box-linux-$(uname -m)"));
        let mac = include_str!("../build-scripts/build-macos.sh");
        assert!(mac.contains("silicon-box-macos-$(uname -m)"));
        let win = include_str!("../build-scripts/build-windows.ps1");
        assert!(win.contains("silicon-box-windows-x86_64.exe"));
        let bundle = include_str!("../build-scripts/build-linux-full.sh");
        assert!(bundle.contains("NAME=silicon-box-linux-full"));
    }
}
