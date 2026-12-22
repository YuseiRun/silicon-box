use std::process::{Command, Stdio};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Official,
    Aur,
    NotFound,
    /// pacman is not available on this host, so repo membership is unknown.
    Unknown,
}

#[derive(Clone, Debug)]
pub struct PackageCheck {
    pub name: String,
    pub source: Source,
}

/// Parse a comma separated list into unique, trimmed names.
pub fn parse(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in input
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
    {
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    out
}

/// Package names end up in a generated shell script - keep them boring.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '+' | '-'))
}

/// Classify package names given what was found in the repos and the AUR.
pub fn assemble(
    names: &[String],
    official: &[String],
    pacman_available: bool,
    aur: &[String],
) -> Vec<PackageCheck> {
    names
        .iter()
        .map(|name| {
            let source = if !valid_name(name) {
                Source::NotFound
            } else if official.iter().any(|found| found == name) {
                Source::Official
            } else if aur.iter().any(|found| found == name) {
                Source::Aur
            } else if !pacman_available {
                Source::Unknown
            } else {
                Source::NotFound
            };
            PackageCheck {
                name: name.clone(),
                source,
            }
        })
        .collect()
}

/// Query pacman and the AUR for every name.
pub fn check(names: &[String]) -> Vec<PackageCheck> {
    let pacman_available = Command::new("pacman")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    let official: Vec<String> = if pacman_available {
        let valid: Vec<String> = names
            .iter()
            .filter(|name| valid_name(name))
            .cloned()
            .collect();
        in_official(&valid)
    } else {
        Vec::new()
    };

    let not_official: Vec<&String> = names
        .iter()
        .filter(|name| valid_name(name) && !official.iter().any(|found| found == *name))
        .collect();
    let aur = aur_lookup(&not_official);

    assemble(names, &official, pacman_available, &aur)
}

/// Names found in the official repos, looked up in one pacman call.
fn in_official(names: &[String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let Ok(out) = Command::new("pacman")
        .arg("-Si")
        .args(names)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    // pacman exits non-zero when some target is missing, but still prints
    // "Name : <package>" for every one it found
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| line.strip_prefix("Name"))
        .filter_map(|rest| rest.trim_start().strip_prefix(':'))
        .map(|name| name.trim().to_string())
        .filter(|name| names.iter().any(|asked| asked == name))
        .collect()
}

fn aur_lookup(names: &[&String]) -> Vec<String> {
    if names.is_empty() {
        return Vec::new();
    }
    let mut cmd = Command::new("curl");
    cmd.args(["-fsSG", "https://aur.archlinux.org/rpc/v5/info"]);
    for name in names {
        cmd.args(["--data-urlencode", &format!("arg[]={name}")]);
    }
    match cmd.output() {
        Ok(output) if output.status.success() => {
            let body = String::from_utf8_lossy(&output.stdout);
            names
                .iter()
                .filter(|name| body.contains(&format!("\"Name\":\"{name}\"")))
                .map(|name| (*name).clone())
                .collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lists() {
        assert_eq!(parse("git, neovim ,, paru,"), vec!["git", "neovim", "paru"]);
        assert_eq!(parse("git, git"), vec!["git"]);
        assert!(parse("   ").is_empty());
    }

    #[test]
    fn rejects_sketchy_names() {
        assert!(valid_name("neovim"));
        assert!(valid_name("python-aiohttp"));
        assert!(valid_name("c++"));
        assert!(!valid_name("foo; rm -rf /"));
        assert!(!valid_name(""));
    }

    #[test]
    fn classifies_packages() {
        let names = parse("git, paru, nope, bad;name");
        let official = vec!["git".to_string()];
        let aur = vec!["paru".to_string()];
        let checks = assemble(&names, &official, true, &aur);

        assert_eq!(checks[0].source, Source::Official);
        assert_eq!(checks[1].source, Source::Aur);
        assert_eq!(checks[2].source, Source::NotFound);
        assert_eq!(checks[3].source, Source::NotFound);
    }

    #[test]
    fn unknown_without_pacman() {
        let names = parse("git");
        let checks = assemble(&names, &[], false, &[]);
        assert_eq!(checks[0].source, Source::Unknown);
    }
}
