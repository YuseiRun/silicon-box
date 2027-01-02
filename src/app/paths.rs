//! Path, completion and parsing helpers.

use super::*;

/// Resolve a user supplied path to an absolute path (tilde expanded).
pub(super) fn absolute_path(raw: &str, base: &Path) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let expanded = if raw == "~" {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(raw))
    } else if let Some(rest) = raw.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(rest))
            .unwrap_or_else(|| PathBuf::from(raw))
    } else {
        PathBuf::from(raw)
    };
    let path = if expanded.is_absolute() {
        expanded
    } else {
        base.join(expanded)
    };
    Some(path.canonicalize().unwrap_or(path))
}

/// NICKNAME.log, or NICKNAME-1.log, NICKNAME-2.log, ... when the name is taken.
pub(super) fn unique_log_path(dir: &Path, base: &str) -> PathBuf {
    let first = dir.join(format!("{base}.log"));
    if !first.exists() {
        return first;
    }
    let mut n = 1;
    loop {
        let candidate = dir.join(format!("{base}-{n}.log"));
        if !candidate.exists() {
            return candidate;
        }
        n += 1;
    }
}

/// Keep a name boring enough for a file name and the generated shell
/// scripts: letters, digits, '.', '_' and '-'.
pub(crate) fn sanitize_stem(raw: &str) -> String {
    let mut cleaned = String::new();
    for c in raw.chars() {
        let c = if c.is_ascii_alphanumeric() || matches!(c, '.' | '_') {
            c
        } else {
            '-'
        };
        if c == '-' && cleaned.ends_with('-') {
            continue;
        }
        cleaned.push(c);
    }
    let cleaned = cleaned.trim_matches(|c| c == '-' || c == '.').to_string();
    if cleaned.is_empty() {
        "vm".to_string()
    } else {
        cleaned
    }
}

/// Directories/files under the typed prefix, like nvim's wildmenu.
/// Starts at the root when the input is empty.
pub(super) fn host_completions(input: &str, base: &Path) -> Vec<String> {
    // expand ~ the same way the path inputs do
    let expanded;
    let input = if input == "~" || input.starts_with("~/") {
        expanded = match std::env::var_os("HOME") {
            Some(home) => format!("{}{}", PathBuf::from(home).display(), &input[1..]),
            None => input.to_string(),
        };
        expanded.as_str()
    } else {
        input
    };
    let (dir, prefix) = if input.is_empty() {
        (PathBuf::from("/"), String::new())
    } else if input.ends_with('/') {
        (PathBuf::from(input), String::new())
    } else {
        let path = Path::new(input);
        let dir = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let prefix = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        (dir, prefix)
    };
    let dir = if dir.is_absolute() {
        dir
    } else {
        base.join(dir)
    };

    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(&prefix) {
                return None;
            }
            let path = dir.join(&name);
            Some(format!(
                "{}{}",
                path.display(),
                if path.is_dir() { "/" } else { "" }
            ))
        })
        .collect();
    out.sort();
    out.dedup();
    out.truncate(8);
    out
}

/// Normalize one pasted inject entry: trim, drop quotes, turn `file://`
/// URIs into plain paths and decode their `%XX` escapes.
pub(super) fn clean_pasted_path(raw: &str) -> String {
    let raw = raw.trim().trim_matches(['\'', '"']);
    match raw.strip_prefix("file://") {
        Some(uri) => percent_decode(uri),
        None => raw.to_string(),
    }
}

pub(super) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a comma/newline separated list of host paths.
pub fn parse_inject_items(input: &str) -> Vec<InjectItem> {
    let mut out: Vec<InjectItem> = Vec::new();
    for raw in input.split([',', '\n']) {
        let raw = raw.trim().trim_matches(['\'', '"']);
        if raw.is_empty() {
            continue;
        }
        let meta = std::fs::metadata(raw).ok();
        let is_dir = meta
            .as_ref()
            .map(|meta| meta.is_dir())
            .unwrap_or_else(|| raw.ends_with('/'));
        let path = raw.trim_end_matches('/').to_string();
        if !out.iter().any(|item| item.path == path) {
            out.push(InjectItem {
                path,
                is_dir,
                exists: meta.is_some(),
            });
        }
    }
    out
}

/// Normalize an absolute path inside the VM; rejects `..`.
pub(super) fn normalize_vm_path(path: &str) -> Option<String> {
    if !path.starts_with('/') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

/// Parse `pacman -Qu` output ("name old -> new") into package names.
pub fn parse_update_names(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absolute_paths_expand_tilde_and_resolve_against_base() {
        assert_eq!(absolute_path("   ", Path::new("/")), None);

        let home = std::env::var_os("HOME").unwrap();
        assert_eq!(
            absolute_path("~", Path::new("/")),
            Some(PathBuf::from(&home))
        );
        assert_eq!(
            absolute_path("~/sub", Path::new("/")),
            Some(PathBuf::from(&home).join("sub"))
        );

        let base = std::env::temp_dir();
        let resolved = absolute_path("some-file", &base).unwrap();
        assert_eq!(resolved, base.join("some-file"));

        // absolute inputs ignore the base
        assert_eq!(absolute_path("/etc", &base), Some(PathBuf::from("/etc")));
    }

    #[test]
    fn log_names_are_versioned() {
        let dir = std::env::temp_dir().join(format!("silicon-box-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        assert_eq!(unique_log_path(&dir, "demo"), dir.join("demo.log"));
        std::fs::write(dir.join("demo.log"), "").unwrap();
        assert_eq!(unique_log_path(&dir, "demo"), dir.join("demo-1.log"));
        std::fs::write(dir.join("demo-1.log"), "").unwrap();
        assert_eq!(unique_log_path(&dir, "demo"), dir.join("demo-2.log"));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stems_stay_boring() {
        assert_eq!(sanitize_stem("My VM!"), "My-VM");
        assert_eq!(sanitize_stem("demo (1)"), "demo-1");
        assert_eq!(sanitize_stem("demo  --  (1)"), "demo-1");
        assert_eq!(sanitize_stem("..."), "vm");
        assert_eq!(sanitize_stem("a.b_c-d"), "a.b_c-d");
    }

    #[test]
    fn completions_list_matching_entries() {
        let dir = std::env::temp_dir().join(format!("silicon-box-comp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("usr")).unwrap();
        std::fs::write(dir.join("usr-file"), "").unwrap();
        std::fs::write(dir.join("other"), "").unwrap();

        let input = format!("{}/us", dir.display());
        let mut found = host_completions(&input, Path::new("/"));
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("usr-file"));
        assert!(found[1].ends_with("usr/"));

        // trailing slash lists the empty directory
        assert!(host_completions(&format!("{}/usr/", dir.display()), Path::new("/")).is_empty());

        // a missing directory has no completions
        assert!(host_completions("/nonexistent/silicon-box/x", Path::new("/")).is_empty());

        // relative input resolves against the base
        found = host_completions("us", &dir);
        assert_eq!(found.len(), 2);

        // ~ expands to HOME
        let home = std::env::var_os("HOME").unwrap();
        let found = host_completions("~", Path::new("/"));
        assert!(found.iter().all(|entry| entry.starts_with(
            PathBuf::from(&home).display().to_string().as_str()
        )));

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn completions_are_sorted_unique_and_capped() {
        let dir = std::env::temp_dir().join(format!("silicon-box-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..12 {
            std::fs::write(dir.join(format!("file-{n:02}")), "").unwrap();
        }
        let found = host_completions(&format!("{}/file", dir.display()), Path::new("/"));
        assert_eq!(found.len(), 8, "truncated to the first eight");
        assert!(found[0].ends_with("file-00"));
        let mut sorted = found.clone();
        sorted.sort();
        assert_eq!(found, sorted);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn pasted_paths_are_cleaned() {
        assert_eq!(clean_pasted_path("  '/tmp/a b'  "), "/tmp/a b");
        assert_eq!(clean_pasted_path("\"/tmp/c\""), "/tmp/c");
        assert_eq!(clean_pasted_path("file:///tmp/my%20file"), "/tmp/my file");
        // a plain path with % is left alone
        assert_eq!(clean_pasted_path("/tmp/50%off"), "/tmp/50%off");
    }

    #[test]
    fn percent_decoding_is_forgiving() {
        assert_eq!(percent_decode("a%20b"), "a b");
        assert_eq!(percent_decode("%zz"), "%zz", "not hex");
        assert_eq!(percent_decode("100%"), "100%", "trailing % kept");
        assert_eq!(percent_decode("%4"), "%4");
        assert_eq!(
            percent_decode("%ff"),
            "\u{fffd}",
            "invalid utf-8 is replaced"
        );
    }

    #[test]
    fn inject_items_are_parsed_and_deduped() {
        let dir = std::env::temp_dir().join(format!("silicon-box-items-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("folder")).unwrap();
        let file = dir.join("file.txt");
        std::fs::write(&file, "").unwrap();

        let input = format!(
            "{}, '{}', {}, ,\nmissing/",
            dir.join("folder").display(),
            file.display(),
            dir.join("folder").display()
        );
        let items = parse_inject_items(&input);
        assert_eq!(items.len(), 3);
        assert!(items[0].is_dir && items[0].exists);
        assert!(!items[1].is_dir && items[1].exists);
        // a missing path ending in / is still treated as a folder
        assert!(items[2].is_dir && !items[2].exists);
        assert_eq!(items[2].path, "missing");

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn vm_paths_are_normalized() {
        assert_eq!(normalize_vm_path("relative"), None);
        assert_eq!(normalize_vm_path("/a/../b"), None);
        assert_eq!(normalize_vm_path("/a//b/./c/"), Some("/a/b/c".into()));
        assert_eq!(normalize_vm_path("/"), Some("/".into()));
    }

    #[test]
    fn update_names_take_the_first_word() {
        assert_eq!(
            parse_update_names("git 2.45.0-1 -> 2.46.0-1\ncurl 8.7-1 -> 8.8-1\n"),
            vec!["git".to_string(), "curl".to_string()]
        );
        assert!(parse_update_names("").is_empty());
    }
}
