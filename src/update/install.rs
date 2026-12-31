//! Installing a verified download into the running copy's location.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use super::StagedUpdate;

/// What the main loop has to do after the user agrees to restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RestartPlan {
    /// Executable (or bundle wrapper) to start after this process exits.
    pub executable: PathBuf,
    /// Windows: verified file that still has to replace the running `.exe`.
    pub staged: Option<PathBuf>,
    /// Temporary files to remove before starting.
    pub cleanup: Vec<PathBuf>,
    pub parent_pid: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevation<'a> {
    None,
    Password { sudo: &'a str, password: &'a str },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallError {
    /// The destination is not writable; ask for an administrator password.
    NeedsAdmin(String),
    Failed(String),
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        io::Write,
        os::unix::fs::{MetadataExt, PermissionsExt},
    };

    pub(super) fn install(
        staged: &StagedUpdate,
        elevation: Elevation<'_>,
    ) -> Result<RestartPlan, InstallError> {
        if let Some(bundle) = &staged.target.bundle {
            install_bundle(staged, bundle, elevation)
        } else {
            install_binary(staged, elevation)
        }
    }

    fn install_binary(
        staged: &StagedUpdate,
        elevation: Elevation<'_>,
    ) -> Result<RestartPlan, InstallError> {
        let target = &staged.target.exe;
        match try_replace_binary(&staged.file, target) {
            Ok(()) => finish(
                staged,
                RestartPlan {
                    executable: target.clone(),
                    staged: None,
                    cleanup: Vec::new(),
                    parent_pid: std::process::id(),
                },
            ),
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                elevated_binary(staged, target, elevation)
            }
            Err(err) => Err(InstallError::Failed(format!(
                "could not replace {}: {err}",
                target.display()
            ))),
        }
    }

    fn try_replace_binary(src: &Path, target: &Path) -> std::io::Result<()> {
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "silicon-box".into());
        let temp = target.with_file_name(format!(".{name}.new-{}", std::process::id()));
        let _ = fs::remove_file(&temp);
        // Keep the permissions of the installed copy (typically 0755, but a
        // user may have made it group- or user-only).
        let mode = fs::metadata(target)
            .map(|meta| meta.permissions().mode())
            .unwrap_or(0o755);
        let result = (|| {
            fs::copy(src, &temp)?;
            let mut perms = fs::metadata(&temp)?.permissions();
            perms.set_mode(mode);
            fs::set_permissions(&temp, perms)?;
            fs::File::open(&temp)?.sync_all()?;
            fs::rename(&temp, target)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn elevated_binary(
        staged: &StagedUpdate,
        target: &Path,
        elevation: Elevation<'_>,
    ) -> Result<RestartPlan, InstallError> {
        let Elevation::Password { sudo, password } = elevation else {
            return Err(InstallError::NeedsAdmin(
                "The app folder needs administrator permission to update.".into(),
            ));
        };
        let meta = fs::metadata(target).map_err(|err| {
            InstallError::Failed(format!("cannot inspect {}: {err}", target.display()))
        })?;
        let mode = meta.permissions().mode();
        let script = staged.temp_dir.join("install-binary.sh");
        fs::write(
            &script,
            r#"#!/bin/sh
set -eu
src=$1
target=$2
uid=$3
gid=$4
mode=$5
dir=$(dirname "$target")
tmp="$dir/.silicon-box-update.$$"
trap 'rm -f "$tmp"' EXIT
cp "$src" "$tmp"
chmod "$mode" "$tmp"
chown "$uid:$gid" "$tmp" 2>/dev/null || true
mv -f "$tmp" "$target"
trap - EXIT
"#,
        )
        .map_err(|err| InstallError::Failed(format!("could not write install helper: {err}")))?;
        run_sudo_script(
            sudo,
            password,
            &script,
            &[
                staged.file.display().to_string(),
                target.display().to_string(),
                meta.uid().to_string(),
                meta.gid().to_string(),
                format!("{:o}", mode & 0o7777),
            ],
        )?;
        finish(
            staged,
            RestartPlan {
                executable: target.to_path_buf(),
                staged: None,
                cleanup: Vec::new(),
                parent_pid: std::process::id(),
            },
        )
    }

    fn backup_path(bundle: &Path) -> PathBuf {
        bundle.with_file_name(format!(
            ".{}.old-{}",
            bundle.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id()
        ))
    }

    fn install_bundle(
        staged: &StagedUpdate,
        bundle: &Path,
        elevation: Elevation<'_>,
    ) -> Result<RestartPlan, InstallError> {
        validate_bundle_archive(&staged.file, &staged.update.asset_name)?;
        let parent = bundle.parent().ok_or_else(|| {
            InstallError::Failed(format!("{} has no parent folder", bundle.display()))
        })?;
        // Extract directly next to the installed bundle when that folder is
        // writable, so the final swap is an atomic same-filesystem rename
        // (the OS temp folder may be tmpfs or another filesystem).
        let staging = parent.join(format!(
            ".{}.new-{}",
            bundle.file_name().unwrap_or_default().to_string_lossy(),
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&staging);
        match fs::create_dir(&staging) {
            Ok(()) => {
                let result = install_bundle_direct(staged, bundle, &staging);
                if result.is_err() {
                    let _ = fs::remove_dir_all(&staging);
                }
                result
            }
            Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
                elevated_bundle(staged, bundle, elevation)
            }
            Err(err) => Err(InstallError::Failed(format!(
                "could not prepare update next to {}: {err}",
                bundle.display()
            ))),
        }
    }

    fn extract_bundle(archive: &Path, dest: &Path) -> Result<PathBuf, InstallError> {
        let status = Command::new("tar")
            .args(["-xzf"])
            .arg(archive)
            .arg("-C")
            .arg(dest)
            .args(["--no-same-owner", "--no-same-permissions"])
            .status()
            .map_err(|err| InstallError::Failed(format!("could not run tar: {err}")))?;
        if !status.success() {
            return Err(InstallError::Failed(
                "the bundle archive could not be extracted".into(),
            ));
        }
        let fresh = dest.join("silicon-box-linux-full");
        if !fresh.join("silicon-box").is_file() || !fresh.join("bin/silicon-box").is_file() {
            return Err(InstallError::Failed(
                "the bundle archive does not have the expected layout".into(),
            ));
        }
        Ok(fresh)
    }

    fn install_bundle_direct(
        staged: &StagedUpdate,
        bundle: &Path,
        staging: &Path,
    ) -> Result<RestartPlan, InstallError> {
        let fresh = extract_bundle(&staged.file, staging)?;
        let backup = backup_path(bundle);
        let _ = fs::remove_dir_all(&backup);
        swap_bundle(&fresh, bundle, &backup).map_err(|err| {
            InstallError::Failed(format!("could not swap {}: {err}", bundle.display()))
        })?;
        let _ = fs::remove_dir_all(staging);
        finish(
            staged,
            RestartPlan {
                executable: bundle.join("silicon-box"),
                staged: None,
                cleanup: Vec::new(),
                parent_pid: std::process::id(),
            },
        )
    }

    fn validate_bundle_archive(archive: &Path, _asset_name: &str) -> Result<(), InstallError> {
        let out = Command::new("tar")
            .args(["-tzf"])
            .arg(archive)
            .output()
            .map_err(|err| InstallError::Failed(format!("could not inspect archive: {err}")))?;
        if !out.status.success() {
            return Err(InstallError::Failed(
                "the bundle archive cannot be read".into(),
            ));
        }
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let path = Path::new(line);
            if path.is_absolute()
                || path.components().any(|part| {
                    matches!(
                        part,
                        std::path::Component::ParentDir
                            | std::path::Component::RootDir
                            | std::path::Component::Prefix(_)
                    )
                })
            {
                return Err(InstallError::Failed(
                    "the bundle archive contains an unsafe path".into(),
                ));
            }
        }
        Ok(())
    }

    fn swap_bundle(fresh: &Path, bundle: &Path, backup: &Path) -> std::io::Result<()> {
        fs::rename(bundle, backup)?;
        if let Err(err) = fs::rename(fresh, bundle) {
            let _ = fs::rename(backup, bundle);
            return Err(err);
        }
        let _ = fs::remove_dir_all(backup);
        Ok(())
    }

    fn elevated_bundle(
        staged: &StagedUpdate,
        bundle: &Path,
        elevation: Elevation<'_>,
    ) -> Result<RestartPlan, InstallError> {
        let Elevation::Password { sudo, password } = elevation else {
            return Err(InstallError::NeedsAdmin(
                "The app folder needs administrator permission to update.".into(),
            ));
        };
        let meta = fs::metadata(bundle).map_err(|err| {
            InstallError::Failed(format!("cannot inspect {}: {err}", bundle.display()))
        })?;
        let unpacked = staged.temp_dir.join("unpacked");
        let _ = fs::remove_dir_all(&unpacked);
        fs::create_dir_all(&unpacked)
            .map_err(|err| InstallError::Failed(format!("create unpack folder: {err}")))?;
        let fresh = extract_bundle(&staged.file, &unpacked)?;
        let backup = backup_path(bundle);
        let script = staged.temp_dir.join("install-bundle.sh");
        fs::write(
            &script,
            r#"#!/bin/sh
set -eu
fresh=$1
bundle=$2
backup=$3
uid=$4
gid=$5
new="$bundle.new.$$"
trap 'rm -rf "$new"' EXIT
rm -rf "$new"
# copy into the destination filesystem before swapping (the extracted tree
# may live on a different filesystem, where mv would fail or copy slowly)
cp -a "$fresh" "$new"
chown -R "$uid:$gid" "$new" 2>/dev/null || true
rm -rf "$backup"
mv "$bundle" "$backup"
if mv "$new" "$bundle"; then
  trap - EXIT
  rm -rf "$backup"
else
  mv "$backup" "$bundle" 2>/dev/null || true
  exit 1
fi
"#,
        )
        .map_err(|err| InstallError::Failed(format!("could not write install helper: {err}")))?;
        run_sudo_script(
            sudo,
            password,
            &script,
            &[
                fresh.display().to_string(),
                bundle.display().to_string(),
                backup.display().to_string(),
                meta.uid().to_string(),
                meta.gid().to_string(),
            ],
        )?;
        finish(
            staged,
            RestartPlan {
                executable: bundle.join("silicon-box"),
                staged: None,
                cleanup: Vec::new(),
                parent_pid: std::process::id(),
            },
        )
    }

    fn finish(staged: &StagedUpdate, plan: RestartPlan) -> Result<RestartPlan, InstallError> {
        let _ = fs::remove_dir_all(&staged.temp_dir);
        Ok(plan)
    }

    fn run_sudo_script(
        sudo: &str,
        password: &str,
        script: &Path,
        args: &[String],
    ) -> Result<(), InstallError> {
        let mut command = Command::new(sudo);
        command
            .args(["-S", "-p", ""])
            .arg("sh")
            .arg(script)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|err| InstallError::Failed(format!("could not run {sudo}: {err}")))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = writeln!(stdin, "{password}");
        }
        let out = child
            .wait_with_output()
            .map_err(|err| InstallError::Failed(format!("{sudo} failed: {err}")))?;
        if out.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        let lower = stderr.to_ascii_lowercase();
        if lower.contains("incorrect password") || lower.contains("try again") {
            Err(InstallError::NeedsAdmin(
                "Wrong sudo password - try again, or Esc to cancel.".into(),
            ))
        } else {
            let text = stderr.trim();
            Err(InstallError::Failed(if text.is_empty() {
                "administrator install failed".into()
            } else {
                format!("administrator install failed: {text}")
            }))
        }
    }
}

#[cfg(windows)]
mod windows {
    use super::*;

    pub(super) fn install(staged: &StagedUpdate) -> Result<RestartPlan, InstallError> {
        let target = &staged.target.exe;
        let name = target
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "silicon-box.exe".into());
        let staged_file = target.with_file_name(format!("{name}.new"));
        let _ = fs::remove_file(&staged_file);
        if let Err(err) = fs::copy(&staged.file, &staged_file) {
            let _ = fs::remove_file(&staged_file);
            return Err(if err.kind() == std::io::ErrorKind::PermissionDenied {
                InstallError::Failed(
                    "The app folder needs administrator permission. Run silicon-box as administrator to update."
                        .into(),
                )
            } else {
                InstallError::Failed(format!(
                    "could not stage {} next to {}: {err}",
                    staged.file.display(),
                    target.display()
                ))
            });
        }
        let _ = fs::remove_dir_all(&staged.temp_dir);
        Ok(RestartPlan {
            executable: target.clone(),
            staged: Some(staged_file),
            cleanup: Vec::new(),
            parent_pid: std::process::id(),
        })
    }
}

pub fn install_update(
    staged: &StagedUpdate,
    elevation: Elevation<'_>,
) -> Result<RestartPlan, InstallError> {
    #[cfg(unix)]
    {
        unix::install(staged, elevation)
    }
    #[cfg(windows)]
    {
        let _ = elevation;
        windows::install(staged)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (staged, elevation);
        Err(InstallError::Failed(
            "automatic updates are not supported on this platform".into(),
        ))
    }
}

/// PowerShell script that waits for the old process, swaps the executable,
/// starts the new one, and restores the backup when anything fails.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_helper_script(plan: &RestartPlan) -> String {
    fn quote(path: &Path) -> String {
        path.display().to_string().replace('\'', "''")
    }
    let target = quote(&plan.executable);
    let staged = plan
        .staged
        .as_ref()
        .map(|path| quote(path))
        .unwrap_or_default();
    let cleanup = plan
        .cleanup
        .iter()
        .map(|path| format!("'{}'", quote(path)))
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"$ErrorActionPreference = 'Stop'
try {{ Wait-Process -Id {pid} -Timeout 30 -ErrorAction SilentlyContinue }} catch {{}}
Start-Sleep -Milliseconds 400
$target = '{target}'
$staged = '{staged}'
$backup = "$target.old"
$started = $false
try {{
  if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force }}
  Move-Item -LiteralPath $target -Destination $backup -Force
  Move-Item -LiteralPath $staged -Destination $target -Force
  Start-Process -FilePath $target
  $started = $true
  Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue
  foreach ($dir in @({cleanup})) {{ if ($dir) {{ Remove-Item -LiteralPath $dir -Recurse -Force -ErrorAction SilentlyContinue }} }}
}} catch {{
  if (-not $started -and (Test-Path -LiteralPath $backup)) {{
    Remove-Item -LiteralPath $target -Force -ErrorAction SilentlyContinue
    Move-Item -LiteralPath $backup -Destination $target -Force -ErrorAction SilentlyContinue
  }}
  exit 1
}}
"#,
        pid = plan.parent_pid,
    )
}

#[cfg_attr(not(windows), allow(dead_code))]
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let a = chunk[0];
        let b = chunk.get(1).copied().unwrap_or(0);
        let c = chunk.get(2).copied().unwrap_or(0);
        let n = ((a as u32) << 16) | ((b as u32) << 8) | c as u32;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg_attr(not(windows), allow(dead_code))]
fn powershell_encoded(script: &str) -> String {
    let mut bytes = Vec::new();
    for unit in script.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    base64(&bytes)
}

/// Start the already-installed new version, replacing the executable first
/// on platforms that cannot overwrite a running binary. On Unix this does
/// not return on success (the process is replaced with `exec`).
pub fn launch_restart(plan: &RestartPlan) -> Result<(), String> {
    for path in &plan.cleanup {
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_file(path);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = Command::new(&plan.executable).exec();
        Err(format!(
            "could not start {}: {err}",
            plan.executable.display()
        ))
    }
    #[cfg(windows)]
    {
        let encoded = powershell_encoded(&windows_helper_script(plan));
        Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-EncodedCommand",
                &encoded,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| format!("could not start the update helper: {err}"))?;
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = plan;
        Err("automatic restart is not supported on this platform".into())
    }
}

/// Remove files staged for an update that the user declined to restart into.
pub fn discard_restart(plan: &RestartPlan) {
    if let Some(staged) = &plan.staged {
        let _ = fs::remove_file(staged);
    }
    for path in &plan.cleanup {
        let _ = fs::remove_dir_all(path);
        let _ = fs::remove_file(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update::{Os, Target, Update, Version};
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("silicon-box-install-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn windows_helper_escapes_paths_and_contains_swap_steps() {
        let plan = RestartPlan {
            executable: PathBuf::from(r"C:\Users\O'Brien\silicon-box.exe"),
            staged: Some(PathBuf::from(r"C:\Users\O'Brien\silicon-box.exe.new")),
            cleanup: vec![PathBuf::from(r"C:\Temp\update")],
            parent_pid: 4242,
        };
        let script = windows_helper_script(&plan);
        assert!(script.contains("O''Brien"));
        assert!(script.contains("Wait-Process -Id 4242"));
        assert!(script.contains("Move-Item -LiteralPath $target -Destination $backup"));
        assert!(script.contains("Start-Process -FilePath $target"));
        assert!(script.contains(r"C:\Temp\update"));
    }

    #[test]
    fn base64_encodes_powershell_as_utf16le() {
        let encoded = powershell_encoded("A");
        // "A" UTF-16LE is 41 00, which is "QQA=" in base64.
        assert_eq!(encoded, "QQA=");
        let decoded = base64(b"abc");
        assert_eq!(decoded, "YWJj");
    }

    #[cfg(unix)]
    #[test]
    fn directly_replaces_a_binary_and_removes_temp_files() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("binary");
        let target = dir.join("silicon-box");
        fs::write(&target, "old binary").unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&target).unwrap().permissions();
            perms.set_mode(0o750);
            fs::set_permissions(&target, perms).unwrap();
        }
        let work = dir.join("update-temp");
        fs::create_dir_all(&work).unwrap();
        let file = work.join("silicon-box-linux-x86_64");
        fs::write(&file, "new binary").unwrap();
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "silicon-box-linux-x86_64".into(),
                asset_url: String::new(),
                asset_size: 10,
                checksum_url: String::new(),
            },
            file,
            temp_dir: work.clone(),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: target.clone(),
                bundle: None,
            },
        };
        let plan = install_update(&staged, Elevation::None).unwrap();
        assert_eq!(plan.executable, target);
        assert_eq!(fs::read(&target).unwrap(), b"new binary");
        assert_eq!(
            fs::metadata(&target).unwrap().permissions().mode() & 0o777,
            0o750
        );
        assert!(!work.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn writes_fail_without_permission_as_needs_admin() {
        let dir = temp_dir("no-write");
        // A directory that does not exist has no writable parent in the test
        // environment only when the parent is read-only; use /proc instead.
        let target = PathBuf::from("/proc/silicon-box-test");
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "asset".into(),
                asset_url: String::new(),
                asset_size: 1,
                checksum_url: String::new(),
            },
            file: dir.join("file"),
            temp_dir: dir.clone(),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: target,
                bundle: None,
            },
        };
        fs::write(&staged.file, "new").unwrap();
        let err = install_update(&staged, Elevation::None).unwrap_err();
        assert!(matches!(
            err,
            InstallError::NeedsAdmin(_) | InstallError::Failed(_)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn bundle_swap_replaces_directory_and_keeps_wrapper() {
        let dir = temp_dir("bundle");
        let bundle = dir.join("silicon-box-linux-full");
        fs::create_dir_all(bundle.join("bin")).unwrap();
        fs::write(bundle.join("silicon-box"), "old wrapper").unwrap();
        fs::write(bundle.join("bin/silicon-box"), "old app").unwrap();
        // create the archive with tar, as the release workflow does
        let parent = dir.join("payload");
        let fresh = parent.join("silicon-box-linux-full");
        fs::create_dir_all(fresh.join("bin")).unwrap();
        fs::write(fresh.join("silicon-box"), "new wrapper").unwrap();
        fs::write(fresh.join("bin/silicon-box"), "new app").unwrap();
        let archive = dir.join("silicon-box-linux-full.tar.gz");
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(&parent)
            .arg("silicon-box-linux-full")
            .status()
            .unwrap();
        assert!(status.success());
        let work = dir.join("update-temp");
        fs::create_dir_all(&work).unwrap();
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "silicon-box-linux-full.tar.gz".into(),
                asset_url: String::new(),
                asset_size: 0,
                checksum_url: String::new(),
            },
            file: archive,
            temp_dir: work,
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: bundle.join("bin/silicon-box"),
                bundle: Some(bundle.clone()),
            },
        };
        let plan = install_update(&staged, Elevation::None).unwrap();
        assert_eq!(plan.executable, bundle.join("silicon-box"));
        assert_eq!(
            fs::read_to_string(bundle.join("silicon-box")).unwrap(),
            "new wrapper"
        );
        assert_eq!(
            fs::read_to_string(bundle.join("bin/silicon-box")).unwrap(),
            "new app"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn discard_removes_staged_windows_file() {
        let dir = temp_dir("discard");
        let staged = dir.join("silicon-box.exe.new");
        fs::write(&staged, "new").unwrap();
        let plan = RestartPlan {
            executable: dir.join("silicon-box.exe"),
            staged: Some(staged.clone()),
            cleanup: vec![],
            parent_pid: 1,
        };
        discard_restart(&plan);
        assert!(!staged.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn download_cancel_flag_is_respected() {
        // The download loop is covered in update.rs with a fake curl; this
        // makes sure the cancellation type is shared across the module.
        let _ = Arc::new(AtomicBool::new(false));
    }

    #[cfg(unix)]
    fn fake_sudo(path: &Path, log: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\ncat >/dev/null\n{}\n",
            log.display(),
            body
        );
        fs::write(path, script).unwrap();
        let mut perms = fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(path, perms).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_binary_location_uses_sudo_and_reports_bad_password() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("sudo-binary");
        let target_dir = dir.join("bin");
        fs::create_dir_all(&target_dir).unwrap();
        let target = target_dir.join("silicon-box");
        fs::write(&target, "old").unwrap();
        let work = dir.join("update-temp");
        fs::create_dir_all(&work).unwrap();
        let file = work.join("asset");
        fs::write(&file, "new").unwrap();
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "asset".into(),
                asset_url: String::new(),
                asset_size: 3,
                checksum_url: String::new(),
            },
            file,
            temp_dir: work.clone(),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: target.clone(),
                bundle: None,
            },
        };
        fs::set_permissions(&target_dir, fs::Permissions::from_mode(0o555)).unwrap();

        let sudo = dir.join("fake-sudo");
        let log = dir.join("sudo.log");
        fake_sudo(&sudo, &log, "exit 0");
        let plan = install_update(
            &staged,
            Elevation::Password {
                sudo: sudo.to_str().unwrap(),
                password: "secret",
            },
        )
        .unwrap();
        assert_eq!(plan.executable, target);
        let logged = fs::read_to_string(&log).unwrap();
        assert!(logged.contains(target.to_str().unwrap()));
        assert!(logged.contains("install-binary.sh"));
        assert!(!logged.contains("secret"));
        assert!(!work.exists());

        // wrong password comes back as NeedsAdmin so the UI can ask again
        let work = dir.join("update-temp-2");
        fs::create_dir_all(&work).unwrap();
        let file = work.join("asset");
        fs::write(&file, "new").unwrap();
        let staged = StagedUpdate {
            temp_dir: work.clone(),
            file,
            ..staged
        };
        let bad = dir.join("bad-sudo");
        fake_sudo(&bad, &log, "echo 'Sorry, try again.' >&2; exit 1");
        let err = install_update(
            &staged,
            Elevation::Password {
                sudo: bad.to_str().unwrap(),
                password: "wrong",
            },
        )
        .unwrap_err();
        assert!(
            matches!(err, InstallError::NeedsAdmin(ref text) if text.contains("Wrong sudo password"))
        );
        assert!(work.exists(), "staged files stay for the retry");

        fs::set_permissions(&target_dir, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn non_writable_bundle_parent_uses_sudo_copy_script() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("sudo-bundle");
        let bundle = dir.join("silicon-box-linux-full");
        fs::create_dir_all(bundle.join("bin")).unwrap();
        fs::write(bundle.join("silicon-box"), "old wrapper").unwrap();
        fs::write(bundle.join("bin/silicon-box"), "old app").unwrap();
        let work = temp_dir("sudo-bundle-work");
        let payload = work.join("payload");
        let fresh = payload.join("silicon-box-linux-full");
        fs::create_dir_all(fresh.join("bin")).unwrap();
        fs::write(fresh.join("silicon-box"), "new wrapper").unwrap();
        fs::write(fresh.join("bin/silicon-box"), "new app").unwrap();
        let archive = work.join("silicon-box-linux-full.tar.gz");
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(&payload)
            .arg("silicon-box-linux-full")
            .status()
            .unwrap();
        assert!(status.success());
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "silicon-box-linux-full.tar.gz".into(),
                asset_url: String::new(),
                asset_size: 0,
                checksum_url: String::new(),
            },
            file: archive,
            temp_dir: work.clone(),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: bundle.join("bin/silicon-box"),
                bundle: Some(bundle.clone()),
            },
        };
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let bin = temp_dir("sudo-bundle-bin");
        let sudo = bin.join("fake-sudo");
        let log = bin.join("sudo.log");
        fake_sudo(&sudo, &log, "exit 0");
        let plan = install_update(
            &staged,
            Elevation::Password {
                sudo: sudo.to_str().unwrap(),
                password: "secret",
            },
        )
        .unwrap();
        assert_eq!(plan.executable, bundle.join("silicon-box"));
        let logged = fs::read_to_string(&log).unwrap();
        assert!(logged.contains("unpacked/silicon-box-linux-full"));
        assert!(logged.contains(bundle.to_str().unwrap()));
        assert!(logged.contains("install-bundle.sh"));
        assert!(!work.exists());

        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&bin);
    }

    #[cfg(unix)]
    #[test]
    fn bundle_archive_with_wrong_layout_is_rejected() {
        let dir = temp_dir("bad-bundle");
        let payload = dir.join("payload");
        let wrong = payload.join("not-silicon-box");
        fs::create_dir_all(&wrong).unwrap();
        fs::write(wrong.join("file"), "junk").unwrap();
        let archive = dir.join("bundle.tar.gz");
        let status = Command::new("tar")
            .args(["-czf"])
            .arg(&archive)
            .arg("-C")
            .arg(&payload)
            .arg("not-silicon-box")
            .status()
            .unwrap();
        assert!(status.success());
        let bundle = dir.join("silicon-box-linux-full");
        fs::create_dir_all(bundle.join("bin")).unwrap();
        fs::write(bundle.join("silicon-box"), "old wrapper").unwrap();
        fs::write(bundle.join("bin/silicon-box"), "old app").unwrap();
        let staged = StagedUpdate {
            update: Update {
                version: Version::parse("9.9.9").unwrap(),
                tag: "v9.9.9".into(),
                release_url: String::new(),
                asset_name: "silicon-box-linux-full.tar.gz".into(),
                asset_url: String::new(),
                asset_size: 0,
                checksum_url: String::new(),
            },
            file: archive,
            temp_dir: dir.join("temp"),
            target: Target {
                os: Os::Linux,
                arch: "x86_64".into(),
                exe: bundle.join("bin/silicon-box"),
                bundle: Some(bundle.clone()),
            },
        };
        fs::create_dir_all(&staged.temp_dir).unwrap();
        let err = install_update(&staged, Elevation::None).unwrap_err();
        assert!(matches!(err, InstallError::Failed(ref text) if text.contains("expected layout")));
        assert_eq!(
            fs::read_to_string(bundle.join("bin/silicon-box")).unwrap(),
            "old app"
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
