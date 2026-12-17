//! Registry type definitions.
//!
//! Types representing package entries in a registry and dependency
//! specifications within registry entries.

use serde::{Deserialize, Serialize};

/// Platform tag on a registry build entry.
///
/// Registries annotate archive variants with a platform string. Known
/// canonical tags parse to [`hpm_package::Platform`]; the `"universal"`
/// sentinel gets its own variant; anything else is preserved verbatim as
/// `Unknown` — an unrecognized future platform tag must not fail
/// deserialization, it just never matches the host.
///
/// String (de)serialization round-trips the original tag exactly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub enum PlatformTag {
    /// A concrete arch-suffixed platform (e.g. `windows-x86_64`).
    Platform(hpm_package::Platform),
    /// The `"universal"` sentinel: the build runs on any platform.
    Universal,
    /// An unrecognized tag, preserved verbatim. Never matches a host
    /// platform, but counts as universal when it spells `"universal"` in
    /// a different case (matching the historical case-insensitive check).
    Unknown(String),
}

impl PlatformTag {
    /// True when this build entry matches the given host platform.
    ///
    /// Only a concrete platform tag can match — `Universal` is handled
    /// separately via [`Self::is_universal`], and a bare-OS or unknown
    /// tag says nothing about the architecture, so it never matches.
    pub fn matches(&self, host: hpm_package::Platform) -> bool {
        matches!(self, PlatformTag::Platform(p) if *p == host)
    }

    /// True when this build entry counts as universal.
    pub fn is_universal(&self) -> bool {
        match self {
            PlatformTag::Universal => true,
            PlatformTag::Unknown(s) => s.eq_ignore_ascii_case("universal"),
            PlatformTag::Platform(_) => false,
        }
    }

    /// The original tag string.
    pub fn as_str(&self) -> &str {
        match self {
            PlatformTag::Platform(p) => p.as_str(),
            PlatformTag::Universal => "universal",
            PlatformTag::Unknown(s) => s,
        }
    }
}

impl From<String> for PlatformTag {
    fn from(s: String) -> Self {
        match s.parse::<hpm_package::Platform>() {
            // Route the exact "universal" spelling to its own variant so
            // Platform(Universal) never exists and `matches` stays strict.
            Ok(hpm_package::Platform::Universal) => PlatformTag::Universal,
            Ok(p) => PlatformTag::Platform(p),
            Err(_) => PlatformTag::Unknown(s),
        }
    }
}

impl From<PlatformTag> for String {
    fn from(tag: PlatformTag) -> Self {
        match tag {
            PlatformTag::Platform(p) => p.as_str().to_string(),
            PlatformTag::Universal => "universal".to_string(),
            PlatformTag::Unknown(s) => s,
        }
    }
}

impl std::fmt::Display for PlatformTag {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single *build* entry in the registry.
///
/// One entry per published archive, not per version: a version released for
/// two platforms has two entries differing in `dl`, `cksum` and `platform`.
/// Callers wanting one row per version go through
/// [`RegistrySet::get_versions`](crate::registry::RegistrySet::get_versions),
/// which collapses the builds. For git-based registries these are stored as
/// one JSON object per line in the package index file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegistryEntry {
    /// Scoped package path (e.g. `creator/slug`), used as the unique identifier.
    pub name: String,
    /// Version string (semver)
    #[serde(rename = "vers")]
    pub version: String,
    /// SHA-256 of the package archive, hex-encoded and prefixed with
    /// `"sha256:"` as the registry serves it (a bare hex digest is accepted
    /// too; see `PackageSource::with_registry_checksum`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cksum: Option<String>,
    /// Download URL for the package archive
    pub dl: String,
    /// Ed25519 signature over the archive *bytes* — the same bytes `cksum`
    /// hashes, not the checksum string — as bare base64, which is what
    /// `packer::sign_archive` produces. Currently write-only: nothing on
    /// the install path reads it, so a wrong or absent signature changes
    /// nothing today.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
    /// Key ID used for signing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<String>,
    /// Houdini version compatibility range (e.g., ">=20.5,<23.0")
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub houdini_compat: Option<String>,
    /// Target platform for this archive variant (None = universal)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<PlatformTag>,
    /// Whether this version has been yanked
    #[serde(default)]
    pub yanked: bool,
    /// Package description (optional, mainly for search results)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Package author(s) (optional, mainly for search results)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Publish timestamp of this version (ISO 8601). Populated by API
    /// registries; git registries may omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Version ranges this version requires of other packages — its
    /// manifest's `[dependencies]` registry entries, as the registry stores
    /// them. The field name is Cargo's index field, which registries already
    /// emitted (as an empty list) before anything read it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deps: Vec<RegistryDep>,
    /// Other archives of this same build, in the registry's order of
    /// preference: typically a smaller solid `.tar.zst` next to the zip in
    /// `dl`. Each holds exactly the tree `dl` holds. hpm downloads the first
    /// one it can read instead of `dl` and falls back to `dl` when that
    /// download fails (see [`crate::PackageSource::with_registry_alternates`]).
    /// Older hpm versions ignore the field and install `dl`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alt: Vec<AltArchive>,
}

/// One alternate archive on a [`RegistryEntry`]: the same build as the
/// entry's `dl`, in another archive format, checksummed and signed on its
/// own because it is a different byte stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AltArchive {
    /// The archive format, e.g. `"tar.zst"`. A format hpm cannot extract
    /// (see [`AltArchive::is_readable`]) is skipped.
    pub fmt: String,
    /// Download URL of this archive.
    pub dl: String,
    /// SHA-256 of this archive's bytes, as `sha256:<hex>` or bare hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cksum: Option<String>,
    /// Ed25519 signature over this archive's bytes (stored, not checked).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
    /// Key ID used for signing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kid: Option<String>,
    /// Size of the archive in bytes, for showing the real download size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

impl AltArchive {
    /// The `fmt` values hpm's extractor reads.
    pub const READABLE_FORMATS: &'static [&'static str] = &["tar.zst", "tar.gz", "zip"];

    /// True when hpm can extract an archive of this format.
    pub fn is_readable(&self) -> bool {
        Self::READABLE_FORMATS
            .iter()
            .any(|f| self.fmt.eq_ignore_ascii_case(f))
    }
}

/// One package-to-package requirement on a [`RegistryEntry`]: `name` is the
/// scoped path of the required package, `req` a semver requirement in
/// Cargo's grammar (`">=0.47, <0.48"`), except that a bare full version
/// (`"0.47.0"`) means exactly that version, as it does in a manifest. See
/// [`crate::registry::solve`] for how a set of these is satisfied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryDep {
    pub name: String,
    pub req: String,
}

/// Search results returned from a registry search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResults {
    /// Matching entries (latest version per package)
    pub packages: Vec<RegistryEntry>,
    /// Total number of matches (may be more than returned)
    pub total: usize,
}

#[cfg(test)]
mod tests {
    use super::*;
    use hpm_package::Platform;

    #[test]
    fn platform_tag_parses_canonical_forms() {
        assert_eq!(
            PlatformTag::from("windows-x86_64".to_string()),
            PlatformTag::Platform(Platform::WindowsX86_64)
        );
        assert_eq!(
            PlatformTag::from("linux-aarch64".to_string()),
            PlatformTag::Platform(Platform::LinuxAarch64)
        );
        assert_eq!(
            PlatformTag::from("universal".to_string()),
            PlatformTag::Universal
        );
    }

    #[test]
    fn platform_tag_bare_os_and_unknown_are_preserved() {
        // A bare OS tag says nothing about the architecture; matching it
        // to x86_64 would be a guess that misroutes ARM hosts.
        for raw in ["WINDOWS", "Linux", "macos", "plan9-amd64", "linux-arm64"] {
            let tag = PlatformTag::from(raw.to_string());
            assert_eq!(tag, PlatformTag::Unknown(raw.to_string()));
            assert!(!tag.matches(Platform::LinuxX86_64));
            assert!(!tag.matches(Platform::WindowsX86_64));
        }
    }

    #[test]
    fn platform_tag_is_universal() {
        assert!(PlatformTag::Universal.is_universal());
        // Historical behavior: the universal check is case-insensitive.
        assert!(PlatformTag::from("UNIVERSAL".to_string()).is_universal());
        assert!(!PlatformTag::from("linux-x86_64".to_string()).is_universal());
        assert!(!PlatformTag::from("plan9-amd64".to_string()).is_universal());
    }

    #[test]
    fn platform_tag_round_trips_original_string_exactly() {
        // Unknown tags (including "UNIVERSAL", which only matches the
        // universal check case-insensitively) must survive verbatim so a
        // deserialize/serialize cycle never rewrites registry data.
        for raw in [
            "windows-x86_64",
            "macos-aarch64",
            "universal",
            "UNIVERSAL",
            "plan9-amd64",
            "",
        ] {
            let json = serde_json::to_string(&raw).unwrap();
            let tag: PlatformTag = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&tag).unwrap(), json, "tag: {raw:?}");
        }
    }

    #[test]
    fn registry_entry_reads_alt_archives() {
        let line = r#"{"name":"acme/rock-tools","vers":"1.2.0","dl":"https://packages.studio.example/rock-tools-1.2.0.zip","cksum":"sha256:aa","alt":[{"fmt":"tar.zst","dl":"https://packages.studio.example/rock-tools-1.2.0.tar.zst","cksum":"sha256:bb","sig":"c2ln","kid":"k1","size":115000000,"future":1}]}"#;
        let entry: RegistryEntry = serde_json::from_str(line).unwrap();
        assert_eq!(
            entry.alt,
            vec![AltArchive {
                fmt: "tar.zst".to_string(),
                dl: "https://packages.studio.example/rock-tools-1.2.0.tar.zst".to_string(),
                cksum: Some("sha256:bb".to_string()),
                sig: Some("c2ln".to_string()),
                kid: Some("k1".to_string()),
                size: Some(115_000_000),
            }]
        );
        assert!(entry.alt[0].is_readable());
        // An entry without alternates writes no `alt` key, so the lines a
        // registry already serves round-trip unchanged.
        let plain: RegistryEntry = serde_json::from_str(
            r#"{"name":"acme/rock-tools","vers":"1.2.0","dl":"https://packages.studio.example/rock-tools-1.2.0.zip"}"#,
        )
        .unwrap();
        assert!(plain.alt.is_empty());
        assert!(!serde_json::to_string(&plain).unwrap().contains("alt"));
    }

    #[test]
    fn alt_archive_readable_formats() {
        let alt = |fmt: &str| AltArchive {
            fmt: fmt.to_string(),
            dl: String::new(),
            cksum: None,
            sig: None,
            kid: None,
            size: None,
        };
        for fmt in ["tar.zst", "TAR.ZST", "tar.gz", "zip"] {
            assert!(alt(fmt).is_readable(), "{fmt}");
        }
        for fmt in ["tar.xz", "7z", "", "zst"] {
            assert!(!alt(fmt).is_readable(), "{fmt}");
        }
    }

    #[test]
    fn registry_entry_with_unknown_platform_deserializes() {
        // An unrecognized future platform tag must not fail deserialization.
        let line = r#"{"name":"acme/mops","vers":"1.0.0","deps":[],"dl":"https://example.com/a.zip","platform":"riscv64-futureos","yanked":false}"#;
        let entry: RegistryEntry = serde_json::from_str(line).unwrap();
        assert_eq!(
            entry.platform,
            Some(PlatformTag::Unknown("riscv64-futureos".to_string()))
        );
    }
}
