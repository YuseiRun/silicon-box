//! Named sets of defaults ("profiles") and the built-in language presets.

/// Name of the profile that holds the plain registry settings.
pub const GENERIC_NAME: &str = "Generic Default";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Min,
    Recommended,
}

impl Variant {
    pub fn label(self) -> &'static str {
        match self {
            Variant::Min => "min",
            Variant::Recommended => "recommended",
        }
    }
}

/// A built-in language preset: one profile per variant.
#[derive(Clone, Copy, Debug)]
pub struct Preset {
    pub language: &'static str,
    pub variant: Variant,
    pub disk: &'static str,
    pub ram: &'static str,
    pub packages: &'static str,
}

impl Preset {
    const fn new(
        language: &'static str,
        variant: Variant,
        disk: &'static str,
        ram: &'static str,
        packages: &'static str,
    ) -> Self {
        Self {
            language,
            variant,
            disk,
            ram,
            packages,
        }
    }

    pub fn name(&self) -> String {
        format!("{} ({})", self.language, self.variant.label())
    }
}

/// Language presets, roughly the top-10 languages of 2026 (TIOBE, the
/// Stack Overflow survey and GitHub Octoverse), in min and recommended
/// flavour. Disk is GiB (the ~4 GiB base VM included), RAM is GiB.
pub const PRESETS: &[Preset] = &[
    Preset::new("Python", Variant::Min, "10", "2", "python python-pip"),
    Preset::new(
        "Python",
        Variant::Recommended,
        "20",
        "4",
        "python python-pip",
    ),
    Preset::new(
        "JavaScript/TypeScript",
        Variant::Min,
        "15",
        "4",
        "nodejs npm",
    ),
    Preset::new(
        "JavaScript/TypeScript",
        Variant::Recommended,
        "40",
        "8",
        "nodejs npm",
    ),
    Preset::new("Java", Variant::Min, "15", "4", "jdk-openjdk maven gradle"),
    Preset::new(
        "Java",
        Variant::Recommended,
        "30",
        "8",
        "jdk-openjdk maven gradle",
    ),
    Preset::new("C/C++", Variant::Min, "10", "2", "cmake clang gdb"),
    Preset::new("C/C++", Variant::Recommended, "20", "4", "cmake clang gdb"),
    Preset::new("C# (.NET)", Variant::Min, "15", "4", "dotnet-sdk"),
    Preset::new("C# (.NET)", Variant::Recommended, "30", "8", "dotnet-sdk"),
    Preset::new("Go", Variant::Min, "10", "2", "go"),
    Preset::new("Go", Variant::Recommended, "20", "4", "go"),
    Preset::new("Rust", Variant::Min, "10", "4", "rustup"),
    Preset::new("Rust", Variant::Recommended, "30", "8", "rustup"),
    Preset::new("PHP", Variant::Min, "10", "2", "php composer"),
    Preset::new("PHP", Variant::Recommended, "20", "4", "php composer"),
    Preset::new("Ruby", Variant::Min, "10", "2", "ruby"),
    Preset::new("Ruby", Variant::Recommended, "20", "4", "ruby"),
    Preset::new(
        "Kotlin",
        Variant::Min,
        "15",
        "4",
        "kotlin gradle jdk-openjdk",
    ),
    Preset::new(
        "Kotlin",
        Variant::Recommended,
        "30",
        "8",
        "kotlin gradle jdk-openjdk",
    ),
];

/// The generic name is reserved and can never be a profile.
pub fn is_reserved(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(GENERIC_NAME)
}

/// Split a trailing ` vN` off a name: `"rust v2"` -> `("rust", 2)`.
fn split_version(name: &str) -> (&str, u32) {
    let name = name.trim();
    if let Some(pos) = name.rfind(' ') {
        let (stem, suffix) = name.split_at(pos);
        let suffix = suffix.trim_start();
        if let Some(first) = suffix.chars().next() {
            if first == 'v' || first == 'V' {
                if let Ok(version) = suffix[first.len_utf8()..].parse::<u32>() {
                    if version >= 1 {
                        return (stem, version);
                    }
                }
            }
        }
    }
    (name, 1)
}

/// Next free versioned name for a colliding profile name:
/// `rust` -> `rust v2`, and `rust v3` when `rust v2` already exists.
pub fn next_version_name<'a>(
    existing: impl IntoIterator<Item = &'a str>,
    requested: &str,
) -> String {
    let requested = requested.trim();
    let (stem, _) = split_version(requested);
    let mut highest = 1;
    for name in existing {
        let (other_stem, version) = split_version(name);
        if other_stem.eq_ignore_ascii_case(stem) && version > highest {
            highest = version;
        }
    }
    format!("{stem} v{}", highest + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_have_unique_names() {
        let mut names: Vec<String> = PRESETS.iter().map(|preset| preset.name()).collect();
        let count = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), count);
        assert_eq!(count, 20);
    }

    #[test]
    fn generic_name_is_reserved() {
        assert!(is_reserved("Generic Default"));
        assert!(is_reserved("  generic default "));
        assert!(!is_reserved("Rust (min)"));
    }

    #[test]
    fn versions_increment_past_existing_ones() {
        assert_eq!(next_version_name(["rust"], "rust"), "rust v2");
        assert_eq!(next_version_name(["rust", "rust v2"], "rust"), "rust v3");
        assert_eq!(
            next_version_name(["rust", "rust v2", "rust v4"], "rust"),
            "rust v5"
        );
        // matching is case-insensitive
        assert_eq!(next_version_name(["Rust", "RUST V2"], "rust"), "rust v3");
        // a typed version is folded into its stem
        assert_eq!(next_version_name(["rust v2"], "rust v2"), "rust v3");
        // unrelated names do not count
        assert_eq!(next_version_name(["python", "go v4"], "rust"), "rust v2");
    }

    #[test]
    fn preset_names_can_be_versioned() {
        let existing = ["Rust (min)", "Rust (min) v2"];
        assert_eq!(next_version_name(existing, "Rust (min)"), "Rust (min) v3");
    }
}
