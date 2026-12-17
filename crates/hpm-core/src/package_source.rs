//! `ArchiveFetcher` input — a URL-addressable package source.
//!
//! Path dependencies skip the fetcher entirely (they're copied straight
//! into the dev CAS via `StorageManager::install_as_dev_copy`), so this
//! type only needs to describe a remote download. The lockfile records
//! both URL and path sources via [`LockedSource`] in `lock.rs`.
//!
//! [`LockedSource`]: crate::lock::LockedSource

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::debug;

/// Errors that can occur when constructing a [`PackageSource`].
#[derive(Debug, Error)]
pub enum PackageSourceError {
    #[error("Invalid URL: {0}")]
    InvalidUrl(String),

    #[error("Invalid version: {0}")]
    InvalidVersion(String),

    #[error(
        "Unsupported checksum format '{0}': expected 'sha256:<hex>' or a bare 64-char hex digest"
    )]
    UnsupportedChecksum(String),
}

/// Where a package archive is fetched from. URL-only by design — if you
/// need to record a local path dependency in the lockfile, use
/// [`LockedSource`].
///
/// [`LockedSource`]: crate::lock::LockedSource
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PackageSource {
    /// Direct download URL for the archive.
    pub url: String,
    /// Resolved package version (e.g. `"1.2.3"`).
    pub version: String,
    /// Expected SHA-256 of the archive bytes (lowercase hex, no prefix),
    /// from the registry entry's `cksum`. When present, the fetcher
    /// verifies the downloaded archive against it before extraction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    /// Another archive of the same build to download instead of `url`
    /// (from the registry entry's `alt`). The fetcher tries it first and
    /// falls back to `url` only when its download fails; a checksum
    /// mismatch is an error, not a reason to fall back. `url` stays what
    /// the lockfile records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate: Option<AlternateSource>,
}

/// An alternate archive a [`PackageSource`] prefers over its `url`: the same
/// tree in another archive format, usually a smaller solid `.tar.zst`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AlternateSource {
    /// The registry's `fmt` for it, e.g. `"tar.zst"`.
    pub format: String,
    /// Direct download URL.
    pub url: String,
    /// Expected SHA-256 of this archive's bytes (lowercase hex, no prefix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_sha256: Option<String>,
    /// Size of this archive in bytes, as the registry's `size` states it.
    /// Informational only (see [`PackageSource::expected_download_size`]):
    /// nothing checks the downloaded length against it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}

/// The lowercase hex digest in a registry `cksum` (`"sha256:<hex>"` or bare
/// hex), or an error for a format hpm cannot verify.
fn parse_registry_checksum(raw: &str) -> Result<String, PackageSourceError> {
    let hex = raw.strip_prefix("sha256:").unwrap_or(raw);
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(PackageSourceError::UnsupportedChecksum(raw.to_string()));
    }
    Ok(hex.to_ascii_lowercase())
}

impl PackageSource {
    /// Create a new package source. Validates that `url` is https (or plain
    /// http to this machine, the rule `http::check_transport` applies) and that
    /// `version` is a semantic version.
    pub fn url(
        url: impl Into<String>,
        version: impl Into<String>,
    ) -> Result<Self, PackageSourceError> {
        let url = url.into();
        let version = version.into();

        crate::http::check_transport(&url).map_err(PackageSourceError::InvalidUrl)?;

        if version.is_empty() {
            return Err(PackageSourceError::InvalidVersion(
                "Version cannot be empty".to_string(),
            ));
        }

        if semver::Version::parse(&version).is_err() {
            return Err(PackageSourceError::InvalidVersion(format!(
                "Version must be a semantic version: {}",
                version
            )));
        }

        Ok(Self {
            url,
            version,
            expected_sha256: None,
            alternate: None,
        })
    }

    /// The source for a registry build entry at `version`: its `dl`, its
    /// `cksum`, and the first of its `alt` archives hpm can use (see
    /// [`Self::with_registry_alternates`]).
    pub fn for_registry_entry(
        entry: &crate::registry::RegistryEntry,
        version: impl Into<String>,
    ) -> Result<Self, PackageSourceError> {
        Ok(Self::url(entry.dl.clone(), version)?
            .with_registry_checksum(entry.cksum.as_deref())?
            .with_registry_alternates(&entry.alt))
    }

    /// Prefer the first of `alts` hpm can use: a format it extracts, a URL
    /// it would fetch, and a checksum it can verify. An alternate is never
    /// less verified than the primary archive: once the primary carries a
    /// checksum (call [`Self::with_registry_checksum`] first), an
    /// alternate without one is skipped. An unusable alternate is skipped,
    /// never an error: the primary archive still installs.
    pub fn with_registry_alternates(mut self, alts: &[crate::registry::AltArchive]) -> Self {
        self.alternate = alts.iter().find_map(|alt| {
            if !alt.is_readable() {
                debug!(
                    "Skipping alternate archive {}: format {:?}",
                    alt.dl, alt.fmt
                );
                return None;
            }
            if let Err(e) = crate::http::check_transport(&alt.dl) {
                debug!("Skipping alternate archive {}: {}", alt.dl, e);
                return None;
            }
            let expected_sha256 = match alt.cksum.as_deref().map(parse_registry_checksum) {
                Some(Ok(hex)) => Some(hex),
                Some(Err(e)) => {
                    debug!("Skipping alternate archive {}: {}", alt.dl, e);
                    return None;
                }
                None if self.expected_sha256.is_some() => {
                    debug!("Skipping alternate archive {}: no checksum", alt.dl);
                    return None;
                }
                None => None,
            };
            Some(AlternateSource {
                format: alt.fmt.to_ascii_lowercase(),
                url: alt.dl.clone(),
                expected_sha256,
                size: alt.size,
            })
        });
        self
    }

    /// The size in bytes of the archive hpm will download first, when the
    /// registry stated it: the alternate's `size`. `None` when there is no
    /// alternate (registry entries carry no size for `dl`) or it gave none.
    /// For showing a download size before the download starts; if the
    /// alternate's download fails, the fallback to `url` has another size.
    pub fn expected_download_size(&self) -> Option<u64> {
        self.alternate.as_ref().and_then(|alt| alt.size)
    }

    /// Attach the registry entry's `cksum` (e.g. `"sha256:<hex>"` or bare
    /// hex) as the expected archive digest. A checksum in a format hpm
    /// cannot verify is an error — silently skipping verification because
    /// the format is unrecognized would defeat the check.
    pub fn with_registry_checksum(
        mut self,
        cksum: Option<&str>,
    ) -> Result<Self, PackageSourceError> {
        if let Some(raw) = cksum {
            self.expected_sha256 = Some(parse_registry_checksum(raw)?);
        }
        Ok(self)
    }

    /// Returns true if the source uses secure transport (HTTPS).
    pub fn is_secure(&self) -> bool {
        self.url.starts_with("https://")
    }

    /// Returns a security warning message if the source uses insecure
    /// transport (plain HTTP).
    pub fn security_warning(&self) -> Option<&'static str> {
        if self.is_secure() {
            None
        } else {
            Some("Using insecure HTTP. Consider HTTPS for better security.")
        }
    }
}

impl std::fmt::Display for PackageSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "url:{}@{}", self.url, self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn url_strategy() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("https://pkg.example.com/packages/test/1.0.0/test-1.0.0.zip".to_string()),
            Just(
                "https://api.tumbletrove.com/v1/registry/packages/test/1.0.0/download".to_string()
            ),
            r"https://[a-z]+\.[a-z]+/[a-z]+/[a-z]+".prop_filter("valid url", |s| s.len() < 100),
        ]
    }

    fn version_strategy() -> impl Strategy<Value = String> {
        (0u32..100, 0u32..100, 0u32..1000)
            .prop_map(|(major, minor, patch)| format!("{}.{}.{}", major, minor, patch))
    }

    proptest! {
        /// Display contains both URL and version.
        #[test]
        fn prop_source_display_contains_info(
            url in url_strategy(),
            version in version_strategy()
        ) {
            if let Ok(source) = PackageSource::url(&url, &version) {
                let display = format!("{}", source);
                prop_assert!(display.contains(&url));
                prop_assert!(display.contains(&version));
            }
        }
    }

    #[test]
    fn https_is_secure() {
        let source = PackageSource::url("https://example.com/pkg.zip", "1.0.0").unwrap();
        assert!(source.is_secure());
        assert!(source.security_warning().is_none());
    }

    #[test]
    fn http_is_not_secure() {
        // Plain http is only accepted to this machine, and still warned about.
        let source = PackageSource::url("http://127.0.0.1:8080/pkg.zip", "1.0.0").unwrap();
        assert!(!source.is_secure());
        assert!(source.security_warning().unwrap().contains("insecure"));
    }

    #[test]
    fn rejects_unknown_scheme() {
        assert!(PackageSource::url("file:///local", "1.0.0").is_err());
        assert!(PackageSource::url("git@example.com:foo.git", "1.0.0").is_err());
    }

    #[test]
    fn rejects_empty_version() {
        assert!(PackageSource::url("https://example.com/pkg.zip", "").is_err());
    }
}

#[cfg(test)]
mod alternate_tests {
    use super::*;
    use crate::registry::{AltArchive, RegistryEntry};

    const ZIP_SUM: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const ZST_SUM: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

    fn alt(fmt: &str, dl: &str, cksum: Option<&str>) -> AltArchive {
        AltArchive {
            fmt: fmt.to_string(),
            dl: dl.to_string(),
            cksum: cksum.map(str::to_string),
            sig: None,
            kid: None,
            size: None,
        }
    }

    fn entry(cksum: Option<&str>, alts: Vec<AltArchive>) -> RegistryEntry {
        let mut e = crate::registry::test_support::entry("acme/rock-tools", "1.2.0", false);
        e.dl = "https://packages.studio.example/rock-tools-1.2.0.zip".to_string();
        e.cksum = cksum.map(str::to_string);
        e.alt = alts;
        e
    }

    #[test]
    fn takes_the_first_readable_alternate() {
        let e = entry(
            Some(ZIP_SUM),
            vec![
                alt(
                    "tar.xz",
                    "https://packages.studio.example/a.tar.xz",
                    Some(ZST_SUM),
                ),
                alt(
                    "tar.zst",
                    "https://packages.studio.example/a.tar.zst",
                    Some(ZST_SUM),
                ),
                alt(
                    "tar.gz",
                    "https://packages.studio.example/a.tar.gz",
                    Some(ZST_SUM),
                ),
            ],
        );
        let source = PackageSource::for_registry_entry(&e, "1.2.0").unwrap();
        // The primary stays the zip: it is what the lockfile records.
        assert_eq!(source.url, e.dl);
        assert_eq!(source.expected_sha256.as_deref(), Some(&ZIP_SUM[7..]));
        assert_eq!(source.expected_download_size(), None);
        let chosen = source.alternate.unwrap();
        assert_eq!(chosen.format, "tar.zst");
        assert_eq!(chosen.url, "https://packages.studio.example/a.tar.zst");
        assert_eq!(chosen.expected_sha256.as_deref(), Some(&ZST_SUM[7..]));
    }

    #[test]
    fn skips_alternates_it_cannot_use() {
        let e = entry(
            Some(ZIP_SUM),
            vec![
                // No checksum while the zip has one: would install unverified.
                alt("tar.zst", "https://packages.studio.example/a.tar.zst", None),
                // A checksum hpm cannot verify.
                alt(
                    "tar.zst",
                    "https://packages.studio.example/b.tar.zst",
                    Some("md5:abc"),
                ),
                // Plain http off this machine.
                alt(
                    "tar.zst",
                    "http://packages.studio.example/c.tar.zst",
                    Some(ZST_SUM),
                ),
            ],
        );
        let source = PackageSource::for_registry_entry(&e, "1.2.0").unwrap();
        assert_eq!(source.alternate, None);
        assert_eq!(source.url, e.dl);
    }

    #[test]
    fn an_unchecksummed_alternate_is_used_only_when_the_zip_has_none() {
        let alts = vec![alt(
            "tar.zst",
            "https://packages.studio.example/a.tar.zst",
            None,
        )];
        let source = PackageSource::for_registry_entry(&entry(None, alts), "1.2.0").unwrap();
        assert_eq!(source.alternate.unwrap().expected_sha256, None);
    }

    #[test]
    fn the_download_size_is_the_chosen_alternates() {
        let mut unreadable = alt(
            "tar.xz",
            "https://packages.studio.example/a.tar.xz",
            Some(ZST_SUM),
        );
        unreadable.size = Some(1);
        let mut zst = alt(
            "tar.zst",
            "https://packages.studio.example/a.tar.zst",
            Some(ZST_SUM),
        );
        zst.size = Some(115_000_000);
        let source = PackageSource::for_registry_entry(
            &entry(Some(ZIP_SUM), vec![unreadable, zst]),
            "1.2.0",
        )
        .unwrap();
        assert_eq!(source.expected_download_size(), Some(115_000_000));
        assert_eq!(source.alternate.unwrap().size, Some(115_000_000));
    }

    #[test]
    fn no_alternates_means_none() {
        let source =
            PackageSource::for_registry_entry(&entry(Some(ZIP_SUM), vec![]), "1.2.0").unwrap();
        assert_eq!(source.alternate, None);
        assert_eq!(source.expected_download_size(), None);
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;

    /// Archives are only fetched over https, or plain http to this machine
    /// (a local mirror or a test server).
    #[test]
    fn plain_http_sources_off_this_machine_are_refused() {
        for url in [
            "http://pkg.example.invalid/tools-1.0.0.zip",
            "http://10.0.0.5/tools.zip",
            "HTTP://pkg.example.invalid/tools.zip",
        ] {
            assert!(PackageSource::url(url, "1.0.0").is_err(), "accepted {url}");
        }
        for url in [
            "https://pkg.example.invalid/tools-1.0.0.zip",
            "http://127.0.0.1:8080/tools.zip",
            "http://localhost/tools.zip",
            "http://[::1]:9/tools.zip",
        ] {
            assert!(PackageSource::url(url, "1.0.0").is_ok(), "refused {url}");
        }
    }
}
