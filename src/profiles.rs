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

    /// The other variant.
    pub fn toggled(self) -> Self {
        match self {
            Variant::Min => Variant::Recommended,
            Variant::Recommended => Variant::Min,
        }
    }
}

/// Language and variant of a preset-style profile name (`"Rust (min)"`).
/// Plain names like `"Rust"` are custom profiles and return None.
pub fn preset_variant(name: &str) -> Option<(&'static str, Variant)> {
    let name = name.trim();
    let lower = name.to_ascii_lowercase();
    let (base, variant) = if lower.ends_with(" (min)") {
        (&name[..name.len() - " (min)".len()], Variant::Min)
    } else if lower.ends_with(" (recommended)") {
        (
            &name[..name.len() - " (recommended)".len()],
            Variant::Recommended,
        )
    } else {
        return None;
    };
    let base = base.trim();
    PRESETS
        .iter()
        .find(|preset| preset.variant == variant && preset.language.eq_ignore_ascii_case(base))
        .map(|preset| (preset.language, preset.variant))
}

/// Built-in stats for a language and variant.
pub fn preset_stats(language: &str, variant: Variant) -> Option<&'static Preset> {
    PRESETS
        .iter()
        .find(|preset| preset.variant == variant && preset.language.eq_ignore_ascii_case(language))
}

/// A selectable row in the profile lists. Built-in presets are grouped into
/// one row per language; custom profiles get a row of their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRow<T> {
    pub name: String,
    pub language: Option<&'static str>,
    pub min: Option<T>,
    pub recommended: Option<T>,
}

impl<T: Copy + PartialEq> ProfileRow<T> {
    pub fn is_pair(&self) -> bool {
        self.language.is_some()
    }

    pub fn has_both(&self) -> bool {
        self.min.is_some() && self.recommended.is_some()
    }

    pub fn member(&self, variant: Variant) -> Option<T> {
        if !self.is_pair() {
            return self.min;
        }
        match variant {
            Variant::Min => self.min,
            Variant::Recommended => self.recommended,
        }
    }

    pub fn contains(&self, id: T) -> bool {
        self.min == Some(id) || self.recommended == Some(id)
    }
}

/// Group `(id, name)` profiles into display rows. Pairs are collapsed by
/// language and keep the position of their first member; other names stay
/// individual custom rows.
pub fn group_profiles<T: Copy + PartialEq>(profiles: &[(T, String)]) -> Vec<ProfileRow<T>> {
    let mut rows: Vec<ProfileRow<T>> = Vec::new();
    for (id, name) in profiles {
        if let Some((language, variant)) = preset_variant(name) {
            if let Some(row) = rows.iter_mut().find(|row| row.language == Some(language)) {
                match variant {
                    Variant::Min => row.min = Some(*id),
                    Variant::Recommended => row.recommended = Some(*id),
                }
            } else {
                let mut row = ProfileRow {
                    name: language.to_string(),
                    language: Some(language),
                    min: None,
                    recommended: None,
                };
                match variant {
                    Variant::Min => row.min = Some(*id),
                    Variant::Recommended => row.recommended = Some(*id),
                }
                rows.push(row);
            }
        } else {
            rows.push(ProfileRow {
                name: name.clone(),
                language: None,
                min: Some(*id),
                recommended: None,
            });
        }
    }
    rows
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
    fn preset_names_map_to_language_and_variant() {
        assert_eq!(preset_variant("Rust (min)"), Some(("Rust", Variant::Min)));
        assert_eq!(
            preset_variant("rust (RECOMMENDED)"),
            Some(("Rust", Variant::Recommended))
        );
        assert_eq!(
            preset_variant("JavaScript/TypeScript (min)"),
            Some(("JavaScript/TypeScript", Variant::Min))
        );
        // a plain name is a custom profile, not a preset
        assert_eq!(preset_variant("Rust"), None);
        assert_eq!(preset_variant("my-rust (min)"), None);
        assert_eq!(preset_stats("go", Variant::Min).unwrap().ram, "2");
        assert!(preset_stats("Haskell", Variant::Min).is_none());
    }

    #[test]
    fn variants_toggle_between_each_other() {
        assert_eq!(Variant::Min.toggled(), Variant::Recommended);
        assert_eq!(Variant::Recommended.toggled(), Variant::Min);
    }

    #[test]
    fn profile_rows_group_pairs_and_keep_custom_profiles() {
        let profiles = vec![
            (1, "Rust (min)".to_string()),
            (2, "Rust (recommended)".to_string()),
            (3, "Custom".to_string()),
            (4, "Go (recommended)".to_string()),
            (5, "Rust (min) v2".to_string()),
        ];
        let rows = group_profiles(&profiles);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].name, "Rust");
        assert_eq!(rows[0].language, Some("Rust"));
        assert_eq!((rows[0].min, rows[0].recommended), (Some(1), Some(2)));
        assert!(rows[0].has_both());
        assert!(rows[0].contains(1) && rows[0].contains(2));
        assert_eq!(rows[0].member(Variant::Recommended), Some(2));

        assert_eq!(rows[1].name, "Custom");
        assert!(!rows[1].is_pair());
        assert_eq!(rows[1].member(Variant::Min), Some(3));

        assert_eq!(rows[2].name, "Go");
        assert_eq!((rows[2].min, rows[2].recommended), (None, Some(4)));
        assert!(!rows[2].has_both());

        assert_eq!(rows[3].name, "Rust (min) v2");
        assert!(!rows[3].is_pair());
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
