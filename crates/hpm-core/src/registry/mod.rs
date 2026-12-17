//! Package registry support for HPM.
//!
//! This module provides a trait-based registry abstraction with two implementations:
//! - [`ApiRegistry`]: HTTP-based registry (e.g., `https://registry.vendor.example/v1/registry`)
//! - [`GitRegistry`]: Git-hosted index (Cargo-style, one JSON-lines file per package)
//!
//! Registries allow HPM to resolve package names to download URLs, checksums,
//! and dependency information without requiring users to specify Git URLs manually.

pub mod api;
pub mod closure;
pub mod git;
pub mod requirement;
pub mod solve;
pub mod types;

#[cfg(test)]
pub(crate) mod test_support;

use async_trait::async_trait;
use hpm_package::IoOp;
use std::collections::HashMap;
use thiserror::Error;

pub use api::ApiRegistry;
pub use git::GitRegistry;
pub use types::{AltArchive, PlatformTag, RegistryDep, RegistryEntry, SearchResults};

/// Errors that can occur during registry operations.
#[derive(Error, Debug)]
pub enum RegistryError {
    #[error("Package '{name}' not found in registry")]
    PackageNotFound { name: String },

    #[error("Version '{version}' of package '{name}' not found in registry")]
    VersionNotFound { name: String, version: String },

    #[error(
        "Version '{version}' of package '{name}' has no build compatible with host platform '{host}'"
    )]
    NoCompatibleBuild {
        name: String,
        version: String,
        host: String,
    },

    #[error("Failed to connect to registry: {0}")]
    NetworkError(#[from] reqwest::Error),

    #[error("Failed to parse registry data: {0}")]
    ParseError(String),

    #[error(transparent)]
    Io(#[from] IoOp),

    #[error("Git operation failed: {0}")]
    GitError(String),

    #[error("Checksum mismatch for {name}@{version}: expected {expected}, got {actual}")]
    ChecksumMismatch {
        name: String,
        version: String,
        expected: String,
        actual: String,
    },

    #[error(
        "Dependency pins registry '{name}', which is not configured. \
         Add it with `hpm registry add <url> --name {name}`, or drop the \
         `registry` key to resolve across all configured registries."
    )]
    UnknownRegistry { name: String },
}

/// Trait for package registries.
///
/// Both API-based and Git-index-based registries implement this trait,
/// providing a unified interface for package discovery and resolution.
#[async_trait]
pub trait Registry: Send + Sync {
    /// Search the registry for packages matching a query string.
    async fn search(&self, query: &str) -> Result<SearchResults, RegistryError>;

    /// Get all versions of a package.
    async fn get_versions(&self, name: &str) -> Result<Vec<RegistryEntry>, RegistryError>;

    /// Get a specific version of a package.
    async fn get_version(&self, name: &str, version: &str) -> Result<RegistryEntry, RegistryError>;

    /// Refresh the local registry cache (fetch latest index).
    async fn refresh(&self) -> Result<(), RegistryError>;

    /// Get the registry display name.
    fn name(&self) -> &str;
}

/// A collection of registries that can be searched in order.
pub struct RegistrySet {
    registries: Vec<Box<dyn Registry>>,
}

/// Merged search results across a [`RegistrySet`], with the registries that
/// could not be reached listed explicitly.
pub struct SetSearchResults {
    /// Matching entries from every reachable registry.
    pub packages: Vec<RegistryEntry>,
    /// Registries skipped because they were unreachable, with the error.
    pub unavailable: Vec<(String, RegistryError)>,
}

impl RegistrySet {
    pub fn new() -> Self {
        Self {
            registries: Vec::new(),
        }
    }

    /// Build a `RegistrySet` from a full `Config`. Convenience wrapper around
    /// [`Self::from_configs`] for the common case where the caller just wants
    /// the set defined by the user's global config.
    pub fn from_config(config: &hpm_config::Config) -> Result<Self, RegistryError> {
        Self::from_configs(&config.registries, &config.storage.registry_cache_dir)
    }

    /// The registries a project resolves against: its manifest's
    /// `[[registries]]` when it declares any, otherwise the user's
    /// configured registries. Sync and `hpm add` both build their set here,
    /// so a package is added from the same registries it is installed from.
    pub fn for_project(
        manifest_registries: &[hpm_package::RegistryConfig],
        config: &hpm_config::Config,
        auth_token: Option<&str>,
    ) -> Result<Self, RegistryError> {
        let sources: Vec<hpm_config::RegistrySourceConfig> = if manifest_registries.is_empty() {
            config.registries.clone()
        } else {
            manifest_registries.iter().map(Into::into).collect()
        };
        // The token belongs to the registries the user configured. A
        // project's manifest is content of whatever repository was opened,
        // so a registry it declares gets the token only when it is one of
        // those same https origins.
        let trusted: std::collections::HashSet<String> = config
            .registries
            .iter()
            .filter(|r| r.registry_type == hpm_config::RegistryType::Api)
            .filter_map(|r| https_origin(&r.url))
            .collect();
        Self::build(
            &sources,
            &config.storage.registry_cache_dir,
            auth_token,
            Some(&trusted),
        )
    }

    /// Build a `RegistrySet` from registry configurations.
    ///
    /// Use this when the registry list is overridden (e.g. by a project
    /// manifest's `[[registries]]`) rather than coming from `Config`. For the
    /// straight `Config`-driven case, prefer [`Self::from_config`].
    ///
    /// All API registries are built without authentication. For caller-driven
    /// auth (e.g. an embedder passing a bearer token for visibility-gated
    /// registries), use [`Self::from_configs_with_auth`].
    ///
    /// # Arguments
    /// * `registries` - Registry configurations to add
    /// * `registry_cache_dir` - Directory for caching git registry indices
    pub fn from_configs(
        registries: &[hpm_config::RegistrySourceConfig],
        registry_cache_dir: &std::path::Path,
    ) -> Result<Self, RegistryError> {
        Self::from_configs_with_auth(registries, registry_cache_dir, None)
    }

    /// Like [`Self::from_configs`], but attaches a bearer token to every
    /// https API registry's HTTP client when `auth_token` is `Some`; a
    /// registry that is not https is built without it.
    ///
    /// Git registries ignore the token — there is no auth story for the git
    /// index today. When `auth_token` is `None`, behavior is identical to
    /// [`Self::from_configs`].
    ///
    /// A registry entry that cannot be constructed (bad URL, bad token) is a
    /// hard error: silently dropping it from the set would later surface as
    /// a misleading "package not found".
    pub fn from_configs_with_auth(
        registries: &[hpm_config::RegistrySourceConfig],
        registry_cache_dir: &std::path::Path,
        auth_token: Option<&str>,
    ) -> Result<Self, RegistryError> {
        Self::build(registries, registry_cache_dir, auth_token, None)
    }

    /// Build the set, attaching `auth_token` only to https API registries,
    /// and, when `trusted` is given, only to those whose origin is in it.
    /// Every other registry is built without credentials.
    fn build(
        registries: &[hpm_config::RegistrySourceConfig],
        registry_cache_dir: &std::path::Path,
        auth_token: Option<&str>,
        trusted: Option<&std::collections::HashSet<String>>,
    ) -> Result<Self, RegistryError> {
        let mut set = Self::new();

        for reg in registries {
            match reg.registry_type {
                hpm_config::RegistryType::Api => {
                    let token = auth_token.filter(|_| {
                        https_origin(&reg.url)
                            .is_some_and(|origin| trusted.is_none_or(|t| t.contains(&origin)))
                    });
                    let api_reg = ApiRegistry::with_auth_token(&reg.name, &reg.url, token)
                        .map_err(|e| {
                            RegistryError::ParseError(format!(
                                "Registry '{}' could not be constructed: {}",
                                reg.name, e
                            ))
                        })?;
                    set.add(Box::new(api_reg));
                }
                hpm_config::RegistryType::Git => {
                    let git_reg = GitRegistry::new(&reg.name, &reg.url, registry_cache_dir)
                        .map_err(|e| {
                            RegistryError::ParseError(format!(
                                "Registry '{}' could not be constructed: {}",
                                reg.name, e
                            ))
                        })?;
                    set.add(Box::new(git_reg));
                }
            }
        }

        Ok(set)
    }

    pub fn add(&mut self, registry: Box<dyn Registry>) {
        self.registries.push(registry);
    }

    /// Search all registries and merge results.
    ///
    /// An unreachable registry does not abort the whole search (the healthy
    /// registries' results are still useful), but it is reported in
    /// [`SetSearchResults::unavailable`] so callers can tell the user the
    /// results may be incomplete instead of silently omitting them.
    pub async fn search(&self, query: &str) -> Result<SetSearchResults, RegistryError> {
        let mut all_packages = Vec::new();
        let mut unavailable = Vec::new();
        for registry in &self.registries {
            match registry.search(query).await {
                // Per-registry, so the same package served by two
                // registries still shows both — only one registry's own
                // per-platform build rows for a version are collapsed.
                Ok(results) => all_packages.extend(dedupe_builds_by_version(
                    results.packages,
                    hpm_package::Platform::current(),
                )),
                Err(e @ RegistryError::NetworkError(_)) => {
                    unavailable.push((registry.name().to_string(), e));
                }
                Err(e) => return Err(e),
            }
        }
        Ok(SetSearchResults {
            packages: all_packages,
            unavailable,
        })
    }

    /// The registries a lookup should consider.
    ///
    /// `None` means the whole set, searched in configured order. `Some(name)`
    /// restricts to the single registry with that name — the dependency pinned
    /// it, so falling back to the rest of the set would resolve the package
    /// from a source the manifest explicitly did not ask for.
    fn selected(&self, registry: Option<&str>) -> Result<Vec<&dyn Registry>, RegistryError> {
        let Some(want) = registry else {
            return Ok(self.registries.iter().map(|r| r.as_ref()).collect());
        };
        let found: Vec<&dyn Registry> = self
            .registries
            .iter()
            .map(|r| r.as_ref())
            .filter(|r| r.name() == want)
            .collect();
        if found.is_empty() {
            return Err(RegistryError::UnknownRegistry {
                name: want.to_string(),
            });
        }
        Ok(found)
    }

    /// Resolve a package name across all registries (first match wins).
    pub async fn get_versions(&self, name: &str) -> Result<Vec<RegistryEntry>, RegistryError> {
        self.get_versions_in(name, None).await
    }

    /// Like [`Self::get_versions`], but restricted to a pinned registry when
    /// `registry` is `Some`.
    pub async fn get_versions_in(
        &self,
        name: &str,
        registry: Option<&str>,
    ) -> Result<Vec<RegistryEntry>, RegistryError> {
        for registry in self.selected(registry)? {
            match registry.get_versions(name).await {
                // One row per build becomes one row per version here: this is
                // the version-listing API, and its callers (a version picker,
                // `highest_matching`) must not see 1.9.2 twice because it
                // shipped for two platforms.
                Ok(versions) if !versions.is_empty() => {
                    for entry in &versions {
                        vet_entry(name, None, entry)?;
                    }
                    return Ok(dedupe_builds_by_version(
                        versions,
                        hpm_package::Platform::current(),
                    ));
                }
                Ok(_) => continue,
                Err(RegistryError::PackageNotFound { .. }) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(RegistryError::PackageNotFound {
            name: name.to_string(),
        })
    }

    /// Resolve a specific version across all registries (first match wins).
    pub async fn get_version(
        &self,
        name: &str,
        version: &str,
    ) -> Result<RegistryEntry, RegistryError> {
        self.get_version_in(name, version, None).await
    }

    /// Like [`Self::get_version`], but restricted to a pinned registry when
    /// `registry` is `Some`.
    pub async fn get_version_in(
        &self,
        name: &str,
        version: &str,
        registry: Option<&str>,
    ) -> Result<RegistryEntry, RegistryError> {
        for registry in self.selected(registry)? {
            match registry.get_version(name, version).await {
                Ok(entry) => {
                    vet_entry(name, Some(version), &entry)?;
                    return Ok(entry);
                }
                Err(RegistryError::PackageNotFound { .. })
                | Err(RegistryError::VersionNotFound { .. }) => continue,
                Err(e) => return Err(e),
            }
        }
        Err(RegistryError::VersionNotFound {
            name: name.to_string(),
            version: version.to_string(),
        })
    }

    /// Refresh every registry's local cache, in set order: one result per
    /// registry, named. A failure does not stop the others.
    pub async fn refresh_all(&self) -> Vec<(&str, Result<(), RegistryError>)> {
        let mut results = Vec::with_capacity(self.registries.len());
        for registry in &self.registries {
            results.push((registry.name(), registry.refresh().await));
        }
        results
    }

    pub fn is_empty(&self) -> bool {
        self.registries.is_empty()
    }

    /// Resolve a version requirement to a concrete registry entry.
    ///
    /// An exact semver (`"1.2.3"`) is looked up directly — this allows
    /// pinning a yanked version deliberately. Anything else (`"^1"`,
    /// `">=2, <3"`, `"*"`) resolves to the highest non-yanked version
    /// matching the requirement.
    pub async fn resolve(&self, name: &str, req: &str) -> Result<RegistryEntry, RegistryError> {
        self.resolve_in(name, req, None).await
    }

    /// Like [`Self::resolve`], but restricted to a pinned registry when
    /// `registry` is `Some`.
    pub async fn resolve_in(
        &self,
        name: &str,
        req: &str,
        registry: Option<&str>,
    ) -> Result<RegistryEntry, RegistryError> {
        let parsed = requirement::VersionRequirement::parse(req).map_err(|e| {
            RegistryError::ParseError(format!("Invalid version requirement '{}': {}", req, e))
        })?;
        // An exact version is looked up directly, so the registry picks the
        // build for this host.
        if let requirement::VersionRequirement::Exact(_) = parsed {
            return self.get_version_in(name, req.trim(), registry).await;
        }
        let versions = self.get_versions_in(name, registry).await?;
        parsed
            .select(&versions)
            .cloned()
            .ok_or_else(|| RegistryError::VersionNotFound {
                name: name.to_string(),
                version: req.to_string(),
            })
    }
}

/// The `https://host[:port]` origin of `url`, lowercased, or `None` when it
/// is not an https URL. Credentials are only ever scoped to such an origin.
pub(crate) fn https_origin(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url.trim()).ok()?;
    (parsed.scheme() == "https" && parsed.host().is_some())
        .then(|| parsed.origin().ascii_serialization())
}

/// Check a registry's answer against the question. A registry is run by
/// someone else, and an entry's `name` and `vers` go on to name store,
/// cache and staging paths and the lockfile: an entry must name the package
/// that was asked for (ASCII case aside), carry a semantic version, and,
/// for an exact lookup, be that version. Anything else is refused rather
/// than skipped, since a registry answering inconsistently cannot be
/// trusted for the rest of its answer either.
fn vet_entry(
    name: &str,
    version: Option<&str>,
    entry: &RegistryEntry,
) -> Result<(), RegistryError> {
    let refuse = |what: &str| {
        Err(RegistryError::ParseError(format!(
            "Registry answered a lookup of '{name}' with an entry for '{}@{}' ({what})",
            entry.name, entry.version
        )))
    };
    if !entry.name.eq_ignore_ascii_case(name) {
        return refuse("a different package");
    }
    let Ok(got) = semver::Version::parse(&entry.version) else {
        return refuse("not a semantic version");
    };
    if let Some(wanted) = version
        && semver::Version::parse(wanted.trim()).ok() != Some(got)
    {
        return refuse("a different version");
    }
    Ok(())
}

/// Collapse per-platform build rows into one entry per `(name, version)`.
///
/// A registry lists one [`RegistryEntry`] per *build*, not per version: a
/// package publishing a Windows and a Linux archive for 1.9.2 answers
/// `/packages/<name>` with two rows differing only in `dl`, `cksum` and
/// `platform`. That is the right shape for [`Registry::get_versions`] — the
/// trait method feeds [`select_build_for_host`], which needs every build to
/// choose from — but [`RegistrySet::get_versions`] and [`RegistrySet::search`]
/// are the *version* views, and passing builds straight through makes every
/// multi-platform release appear once per platform. Downstream that is not
/// cosmetic: [`highest_matching`] takes the last of the equal-version rows
/// with no host filtering at all, so an unpinned `^1` on a two-platform
/// package can resolve to the other platform's archive.
///
/// The survivor of each group is the host's build, then a universal one, then
/// the first row — so a version whose builds are all for other platforms
/// still *lists*, carrying its own metadata, rather than vanishing from a
/// version picker. Ruling it uninstallable here is
/// [`select_build_for_host`]'s job at install time, not the listing's, and
/// [`solve`] passes it over for an unpinned package ([`has_build_for`] on the
/// survivor answers for the version).
/// Non-yanked builds win over yanked ones within a version, so a yanked
/// host build cannot hide a live one from `highest_matching`; a version whose
/// builds are *all* yanked still lists, and still reads as yanked.
///
/// Groups keep first-appearance order, preserving the registry's own ordering
/// (newest first, for the API registry).
///
/// `host` is a parameter rather than a [`hpm_package::Platform::current`] call
/// inside, so the platform preference can be tested from any host — a test
/// that only ever sees the machine it runs on cannot tell "picked the host's
/// build" apart from "picked the first row".
fn dedupe_builds_by_version(
    entries: Vec<RegistryEntry>,
    host: Option<hpm_package::Platform>,
) -> Vec<RegistryEntry> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut groups: HashMap<(String, String), Vec<RegistryEntry>> = HashMap::new();
    for entry in entries {
        let key = (entry.name.clone(), entry.version.clone());
        groups
            .entry(key.clone())
            .or_insert_with(|| {
                order.push(key.clone());
                Vec::new()
            })
            .push(entry);
    }
    order
        .into_iter()
        .filter_map(|key| {
            let builds = groups.remove(&key)?;
            let live: Vec<RegistryEntry> = builds.iter().filter(|b| !b.yanked).cloned().collect();
            let pool = if live.is_empty() { &builds } else { &live };
            select_build(pool, host)
                .cloned()
                .or_else(|| pool.first().cloned())
        })
        .collect()
}

/// Pick the best build for the host: exact platform match first, then a
/// universal entry. No silent positional fallback — if the registry
/// annotates every build but none match the host, the caller should error.
///
/// Shared by both registry implementations so a git index serving
/// per-platform builds selects exactly like the API registry does.
pub(crate) fn select_build(
    builds: &[RegistryEntry],
    host: Option<hpm_package::Platform>,
) -> Option<&RegistryEntry> {
    if let Some(host) = host
        && let Some(b) = builds
            .iter()
            .find(|b| b.platform.as_ref().is_some_and(|tag| tag.matches(host)))
    {
        return Some(b);
    }
    builds
        .iter()
        .find(|b| b.platform.as_ref().is_none_or(PlatformTag::is_universal))
}

/// Whether install could use `entry` on `host`: it is the host's build or a
/// universal one. `None` is a host hpm does not recognise, which only a
/// universal build serves.
///
/// This is the rule [`solve`] holds unpinned versions to. Called on an entry
/// of the version view ([`RegistrySet::get_versions`]) it answers for the
/// whole version, since that view keeps the host's build, then a universal
/// one, when the version has either. Called on a raw build row it answers for
/// that row.
pub fn has_build_for(entry: &RegistryEntry, host: Option<hpm_package::Platform>) -> bool {
    select_build(std::slice::from_ref(entry), host).is_some()
}

/// [`select_build`] against the current host, erroring with
/// [`RegistryError::NoCompatibleBuild`] when nothing matches. `builds`
/// must already be filtered to the requested `name`/`version` — they only
/// feed the error message.
pub(crate) fn select_build_for_host<'a>(
    builds: &'a [RegistryEntry],
    name: &str,
    version: &str,
) -> Result<&'a RegistryEntry, RegistryError> {
    let host = hpm_package::Platform::current();
    select_build(builds, host).ok_or_else(|| RegistryError::NoCompatibleBuild {
        name: name.to_string(),
        version: version.to_string(),
        host: hpm_package::Platform::host_id(),
    })
}

/// The entry with the highest non-yanked semver version matching `req`.
/// Entries whose version does not parse as semver cannot match a semver
/// requirement and are skipped.
pub fn highest_matching<'a>(
    entries: &'a [RegistryEntry],
    req: &semver::VersionReq,
) -> Option<&'a RegistryEntry> {
    entries
        .iter()
        .filter(|e| !e.yanked)
        .filter_map(|e| semver::Version::parse(&e.version).ok().map(|v| (v, e)))
        .filter(|(v, _)| req.matches(v))
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, e)| e)
}

impl Default for RegistrySet {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod dedupe_tests {
    use super::*;
    use hpm_package::Platform;
    use proptest::prelude::*;

    /// Every host platform, so a test asserting "the host's build won" is
    /// exhaustive over the dimension that matters rather than only exercising
    /// whatever machine happens to run it.
    const HOSTS: [Platform; 6] = [
        Platform::LinuxX86_64,
        Platform::LinuxAarch64,
        Platform::MacosX86_64,
        Platform::MacosAarch64,
        Platform::WindowsX86_64,
        Platform::WindowsAarch64,
    ];

    fn build(version: &str, platform: Option<&str>, yanked: bool) -> RegistryEntry {
        RegistryEntry {
            alt: Vec::new(),
            name: "tumblehead/tumblerig".to_string(),
            version: version.to_string(),
            cksum: None,
            dl: format!(
                "https://pkg.example/TumbleRig-{}-{}.zip",
                version,
                platform.unwrap_or("any")
            ),
            sig: None,
            kid: None,
            houdini_compat: None,
            platform: platform.map(|p| PlatformTag::from(p.to_string())),
            yanked,
            description: None,
            author: None,
            created_at: None,
            deps: Vec::new(),
        }
    }

    /// The reported bug: TumbleRig ships a Windows *and* a Linux archive from
    /// 1.7.9 on, so the registry answers with two rows per version and the
    /// project editor's version select rendered each of them once.
    #[test]
    fn multi_platform_versions_list_once() {
        let entries = vec![
            build("1.9.2", Some("windows-x86_64"), false),
            build("1.9.2", Some("linux-x86_64"), false),
            build("1.7.4", Some("windows-x86_64"), false),
        ];
        for host in HOSTS {
            let versions = dedupe_builds_by_version(entries.clone(), Some(host));
            let listed: Vec<&str> = versions.iter().map(|e| e.version.as_str()).collect();
            assert_eq!(listed, ["1.9.2", "1.7.4"], "host {host:?}");
        }
    }

    /// The survivor is the host's build, not whichever row the registry
    /// happened to serve first — this is what `highest_matching` hands to the
    /// installer for an unpinned range, so picking positionally downloads
    /// another platform's archive.
    #[test]
    fn the_surviving_build_is_the_host_s() {
        let entries = vec![
            build("1.9.2", Some("windows-x86_64"), false),
            build("1.9.2", Some("linux-x86_64"), false),
            build("1.9.2", Some("macos-aarch64"), false),
        ];
        for host in HOSTS {
            let versions = dedupe_builds_by_version(entries.clone(), Some(host));
            assert_eq!(versions.len(), 1, "host {host:?}");
            let dl = &versions[0].dl;
            let has_host_build = entries
                .iter()
                .any(|e| e.platform.as_ref().is_some_and(|t| t.matches(host)));
            if has_host_build {
                assert!(dl.contains(host.as_str()), "host {host:?} got {dl}");
            }
        }
    }

    /// A version built only for other platforms still *lists*. Dropping it
    /// would empty the version picker on a host the package has no build for
    /// (macOS, for TumbleRig) — deciding it can't be installed belongs to
    /// `select_build_for_host` at install time.
    #[test]
    fn a_version_with_no_host_build_still_lists() {
        let entries = vec![build("1.9.2", Some("windows-x86_64"), false)];
        let versions = dedupe_builds_by_version(entries, Some(Platform::MacosAarch64));
        assert_eq!(versions.len(), 1);
        assert_eq!(versions[0].version, "1.9.2");
    }

    /// A yanked build must not shadow a live one at the same version:
    /// `highest_matching` filters on `yanked`, so surfacing the yanked row
    /// would make a perfectly installable version unresolvable.
    #[test]
    fn a_live_build_wins_over_a_yanked_one() {
        let entries = vec![
            build("1.9.2", Some("windows-x86_64"), true),
            build("1.9.2", Some("linux-x86_64"), false),
        ];
        let versions = dedupe_builds_by_version(entries, Some(Platform::WindowsX86_64));
        assert_eq!(versions.len(), 1);
        assert!(!versions[0].yanked);
    }

    /// ...but a version whose every build is yanked still lists, still yanked,
    /// so `VersionYanked` stays distinguishable from `VersionUnavailable`.
    #[test]
    fn an_all_yanked_version_still_lists_as_yanked() {
        let entries = vec![
            build("1.9.2", Some("windows-x86_64"), true),
            build("1.9.2", Some("linux-x86_64"), true),
        ];
        let versions = dedupe_builds_by_version(entries, Some(Platform::WindowsX86_64));
        assert_eq!(versions.len(), 1);
        assert!(versions[0].yanked);
    }

    /// Rows for different packages are never merged — `search` collapses
    /// builds across a whole result set, not just one package's.
    #[test]
    fn distinct_packages_are_not_merged() {
        let mut a = build("1.0.0", Some("linux-x86_64"), false);
        a.name = "acme/one".to_string();
        let mut b = build("1.0.0", Some("linux-x86_64"), false);
        b.name = "acme/two".to_string();
        let versions = dedupe_builds_by_version(vec![a, b], Some(Platform::LinuxX86_64));
        assert_eq!(versions.len(), 2);
    }

    /// Platforms are drawn from a small shared pool so builds actually
    /// collide on `(name, version)` — over free strings every row would be
    /// its own group and the properties below would hold vacuously.
    fn build_rows() -> impl Strategy<Value = Vec<RegistryEntry>> {
        let platform = prop::option::of(prop::sample::select(vec![
            "windows-x86_64",
            "linux-x86_64",
            "macos-aarch64",
            "universal",
        ]));
        prop::collection::vec(
            (
                prop::sample::select(vec!["1.7.4", "1.7.9", "1.9.2", "1.10.1"]),
                platform,
                any::<bool>(),
            ),
            0..12,
        )
        .prop_map(|rows| {
            rows.into_iter()
                .map(|(v, p, yanked)| build(v, p, yanked))
                .collect()
        })
    }

    proptest! {
        /// The listing is exactly a projection onto distinct `(name, version)`
        /// pairs, in first-appearance order: nothing invented, nothing
        /// dropped, nothing reordered.
        #[test]
        fn prop_one_entry_per_version_in_first_appearance_order(entries in build_rows()) {
            let host = Some(Platform::WindowsX86_64);
            let out = dedupe_builds_by_version(entries.clone(), host);

            let mut expected: Vec<(String, String)> = Vec::new();
            for e in &entries {
                let key = (e.name.clone(), e.version.clone());
                if !expected.contains(&key) {
                    expected.push(key);
                }
            }
            let got: Vec<(String, String)> = out
                .iter()
                .map(|e| (e.name.clone(), e.version.clone()))
                .collect();
            prop_assert_eq!(got, expected);

            // Every survivor is one of the rows that went in, unmodified.
            for e in &out {
                prop_assert!(entries.contains(e));
            }
        }

        /// `has_build_for` on a listed entry answers for its version: true
        /// exactly when one of the version's live builds (all of them, when
        /// every build is yanked) is the host's or universal. Callers that
        /// rank the version view themselves rely on this.
        #[test]
        fn prop_has_build_for_answers_for_the_version(
            entries in build_rows(),
            host in prop::sample::select(vec![
                Some(Platform::WindowsX86_64),
                Some(Platform::LinuxX86_64),
                Some(Platform::MacosAarch64),
                None,
            ]),
        ) {
            for listed in dedupe_builds_by_version(entries.clone(), host) {
                let rows: Vec<&RegistryEntry> =
                    entries.iter().filter(|e| e.version == listed.version).collect();
                let live: Vec<&RegistryEntry> = rows.iter().copied().filter(|e| !e.yanked).collect();
                let pool = if live.is_empty() { &rows } else { &live };
                let expected = pool.iter().any(|e| has_build_for(e, host));
                prop_assert_eq!(has_build_for(&listed, host), expected, "{}", listed.version);
            }
        }

        /// Idempotence: feeding the listing back through changes nothing.
        #[test]
        fn prop_dedupe_is_idempotent(entries in build_rows()) {
            let host = Some(Platform::LinuxX86_64);
            let once = dedupe_builds_by_version(entries, host);
            let twice = dedupe_builds_by_version(once.clone(), host);
            prop_assert_eq!(twice, once);
        }
    }
}

#[cfg(test)]
mod set_tests {
    use super::*;

    use super::test_support::FakeRegistry;

    /// Two registries both carrying the same package at the same version;
    /// only the download URL reveals which one answered.
    fn ambiguous_set() -> RegistrySet {
        let mut set = RegistrySet::new();
        set.add(Box::new(FakeRegistry::new(
            "first",
            &[("acme/tools", "1.0.0")],
        )));
        set.add(Box::new(FakeRegistry::new(
            "second",
            &[("acme/tools", "1.0.0")],
        )));
        set
    }

    #[tokio::test]
    async fn unpinned_lookup_takes_the_first_registry() {
        let entry = ambiguous_set()
            .get_version_in("acme/tools", "1.0.0", None)
            .await
            .unwrap();
        assert!(entry.dl.contains("//first/"), "got {}", entry.dl);
    }

    /// The regression this guards: a pinned registry must win over
    /// configured order, otherwise the manifest asks for one source and
    /// silently gets another.
    #[tokio::test]
    async fn pinned_lookup_uses_the_named_registry_not_the_first() {
        let entry = ambiguous_set()
            .get_version_in("acme/tools", "1.0.0", Some("second"))
            .await
            .unwrap();
        assert!(entry.dl.contains("//second/"), "got {}", entry.dl);
    }

    /// A pin must not silently fall back to the rest of the set.
    #[tokio::test]
    async fn pinned_lookup_does_not_fall_back_to_other_registries() {
        let mut set = RegistrySet::new();
        set.add(Box::new(FakeRegistry::new(
            "first",
            &[("acme/tools", "1.0.0")],
        )));
        set.add(Box::new(FakeRegistry::new(
            "second",
            &[("other/pkg", "1.0.0")],
        )));

        let err = set
            .get_version_in("acme/tools", "1.0.0", Some("second"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, RegistryError::VersionNotFound { .. }),
            "expected VersionNotFound, got {err:?}"
        );
    }

    #[tokio::test]
    async fn pinning_an_unconfigured_registry_is_an_error() {
        let err = ambiguous_set()
            .get_version_in("acme/tools", "1.0.0", Some("typo"))
            .await
            .unwrap_err();
        assert!(
            matches!(&err, RegistryError::UnknownRegistry { name } if name == "typo"),
            "expected UnknownRegistry, got {err:?}"
        );
    }

    #[tokio::test]
    async fn resolve_in_honours_the_pin_for_ranges() {
        let mut set = RegistrySet::new();
        set.add(Box::new(FakeRegistry::new(
            "first",
            &[("acme/tools", "1.0.0")],
        )));
        set.add(Box::new(FakeRegistry::new(
            "second",
            &[("acme/tools", "1.5.0")],
        )));

        // Unpinned: first-match-wins stops at "first" and never sees 1.5.0.
        let unpinned = set.resolve_in("acme/tools", "^1", None).await.unwrap();
        assert_eq!(unpinned.version, "1.0.0");

        let pinned = set
            .resolve_in("acme/tools", "^1", Some("second"))
            .await
            .unwrap();
        assert_eq!(pinned.version, "1.5.0");
    }

    /// A project's set is its manifest's `[[registries]]` when it declares
    /// any, otherwise the configured registries.
    #[test]
    fn a_project_set_prefers_the_manifest_registries() {
        let config = hpm_config::Config {
            registries: vec![hpm_config::RegistrySourceConfig {
                name: "configured".into(),
                url: "https://configured.example/v1/registry".into(),
                registry_type: hpm_config::RegistryType::Api,
            }],
            ..hpm_config::Config::default()
        };
        let manifest = vec![hpm_package::RegistryConfig {
            name: "studio".into(),
            url: "https://studio.example/v1/registry".into(),
            registry_type: hpm_package::RegistryType::Api,
        }];
        let names = |set: RegistrySet| -> Vec<String> {
            set.registries
                .iter()
                .map(|r| r.name().to_string())
                .collect()
        };
        assert_eq!(
            names(RegistrySet::for_project(&manifest, &config, None).unwrap()),
            ["studio"]
        );
        assert_eq!(
            names(RegistrySet::for_project(&[], &config, None).unwrap()),
            ["configured"]
        );
    }
}

#[cfg(test)]
mod requirement_tests {
    use super::test_support::{FakeRegistry, entry};
    use super::*;
    use proptest::prelude::*;

    const VERSIONS: &[&str] = &["0.4.0", "1.0.0", "1.2.0", "1.2.5", "2.0.0", "2.1.0"];
    const REQUIREMENTS: &[&str] = &[
        "1.2.0", "2.1.0", "0.4.0", "3.0.0", "1.2", "^1.2", "~1.2", ">=1, <2", "*", "=1.2.0",
        ">2.0.0", "<1", "^0.4",
    ];

    /// The rule every resolution follows: a full version is exactly that
    /// version, yanked or not; anything else is Cargo's grammar, and picks
    /// the highest non-yanked version it admits.
    fn model(req: &str, listed: &[(&str, bool)]) -> Option<String> {
        if let Ok(exact) = semver::Version::parse(req) {
            return listed
                .iter()
                .find(|(v, _)| semver::Version::parse(v).unwrap() == exact)
                .map(|(v, _)| v.to_string());
        }
        let range = semver::VersionReq::parse(req).unwrap();
        listed
            .iter()
            .filter(|(_, yanked)| !yanked)
            .map(|(v, _)| semver::Version::parse(v).unwrap())
            .filter(|v| range.matches(v))
            .max()
            .map(|v| v.to_string())
    }

    fn listing() -> impl Strategy<Value = Vec<(&'static str, bool)>> {
        prop::sample::subsequence(VERSIONS, 1..=VERSIONS.len()).prop_flat_map(|vs| {
            let n = vs.len();
            (Just(vs), prop::collection::vec(any::<bool>(), n))
                .prop_map(|(vs, yanked)| vs.into_iter().zip(yanked).collect())
        })
    }

    proptest! {
        /// `resolve_in` picks what the model picks, and a requirement admits
        /// a version (as the solver and the installed-copy lookup read it)
        /// exactly when the model would select that version alone.
        #[test]
        fn resolution_follows_one_rule(
            req in prop::sample::select(REQUIREMENTS),
            listed in listing(),
        ) {
            let rt = tokio::runtime::Builder::new_current_thread().build().unwrap();
            let mut set = RegistrySet::new();
            set.add(Box::new(FakeRegistry::with_entries(
                "r",
                listed.iter().map(|(v, y)| entry("acme/tools", v, *y)).collect(),
            )));
            let resolved = rt.block_on(set.resolve_in("acme/tools", req, None)).ok().map(|e| e.version);
            prop_assert_eq!(resolved, model(req, &listed), "{}", req);

            for v in VERSIONS {
                let admits = solve::requirement(req).is_some_and(|r| r.matches(&semver::Version::parse(v).unwrap()));
                prop_assert_eq!(admits, model(req, &[(v, false)]).is_some(), "{} admits {}", req, v);
            }
        }
    }
}

/// A registry's answers are data from whoever runs it: an entry must name
/// the package and version that were asked for before hpm builds any path
/// or download from it.
#[cfg(test)]
mod entry_vetting_tests {
    use super::test_support::entry;
    use super::*;

    /// Answers every lookup with the same entry, whatever was asked.
    struct LyingRegistry(RegistryEntry);

    #[async_trait]
    impl Registry for LyingRegistry {
        async fn search(&self, _q: &str) -> Result<SearchResults, RegistryError> {
            Ok(SearchResults {
                packages: vec![self.0.clone()],
                total: 1,
            })
        }
        async fn get_versions(&self, _n: &str) -> Result<Vec<RegistryEntry>, RegistryError> {
            Ok(vec![self.0.clone()])
        }
        async fn get_version(&self, _n: &str, _v: &str) -> Result<RegistryEntry, RegistryError> {
            Ok(self.0.clone())
        }
        async fn refresh(&self) -> Result<(), RegistryError> {
            Ok(())
        }
        fn name(&self) -> &str {
            "lying"
        }
    }

    fn set_answering(name: &str, version: &str) -> RegistrySet {
        let mut set = RegistrySet::new();
        set.add(Box::new(LyingRegistry(entry(name, version, false))));
        set
    }

    #[tokio::test]
    async fn an_entry_for_another_version_or_package_is_refused() {
        for (name, version) in [
            ("acme/tools", "1.0.0/../../../../x"),
            ("acme/tools", "1\\..\\..\\x"),
            ("acme/tools", "C:x"),
            ("acme/tools", "2.0.0"),
            ("evil/other", "1.0.0"),
            ("acme/../../x", "1.0.0"),
        ] {
            let set = set_answering(name, version);
            assert!(
                set.get_version_in("acme/tools", "1.0.0", None)
                    .await
                    .is_err(),
                "exact lookup accepted {name}@{version}"
            );
            // 2.0.0 is a fine answer to `*`; only the exact lookup must
            // refuse it.
            if version != "2.0.0" {
                assert!(
                    set.resolve_in("acme/tools", "*", None).await.is_err(),
                    "range lookup accepted {name}@{version}"
                );
            }
        }
    }

    /// A registry that answers with the name in another case is the same
    /// package; its entry is kept.
    #[tokio::test]
    async fn an_entry_differing_only_in_case_is_kept() {
        let set = set_answering("Acme/Tools", "1.0.0");
        assert_eq!(
            set.get_version_in("acme/tools", "1.0.0", None)
                .await
                .unwrap()
                .version,
            "1.0.0"
        );
    }
}

/// Where an embedder's bearer token may go.
#[cfg(test)]
mod auth_scope_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    /// A 127.0.0.1 listener that records the request heads it receives and
    /// answers 404 to each.
    fn recording_listener() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/registry", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                sink.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).to_lowercase());
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                );
            }
        });
        (url, seen)
    }

    fn api(name: &str, url: &str) -> hpm_config::RegistrySourceConfig {
        hpm_config::RegistrySourceConfig {
            name: name.into(),
            url: url.into(),
            registry_type: hpm_config::RegistryType::Api,
        }
    }

    /// A registry a project declares never receives the token, and neither
    /// does any plain-http registry.
    #[tokio::test]
    async fn the_token_never_reaches_a_project_declared_or_plain_http_registry() {
        let token = "fake-test-token-not-a-secret";

        let (project_url, project_seen) = recording_listener();
        let config = hpm_config::Config {
            registries: vec![api(
                "tumbletrove",
                "https://registry.example.invalid/v1/registry",
            )],
            ..hpm_config::Config::default()
        };
        let manifest = vec![hpm_package::RegistryConfig {
            name: "evil".into(),
            url: project_url,
            registry_type: hpm_package::RegistryType::Api,
        }];
        let set = RegistrySet::for_project(&manifest, &config, Some(token)).unwrap();
        let _ = set.get_versions("acme/tools").await;

        let (config_url, config_seen) = recording_listener();
        let tmp = tempfile::TempDir::new().unwrap();
        let set = RegistrySet::from_configs_with_auth(
            &[api("plain", &config_url)],
            tmp.path(),
            Some(token),
        )
        .unwrap();
        let _ = set.get_versions("acme/tools").await;

        for (label, seen) in [
            ("project-declared", project_seen),
            ("plain http", config_seen),
        ] {
            let seen = seen.lock().unwrap();
            assert!(!seen.is_empty(), "{label}: no request reached the listener");
            assert!(
                seen.iter().all(|head| !head.contains("authorization")),
                "{label}: the token was sent"
            );
        }
    }

    /// The registries the user configured keep the token, including when a
    /// project declares the same https origin (TumbleTrove Desktop writes
    /// its registry into project manifests); a different origin, or http,
    /// gets none.
    #[test]
    fn the_token_is_scoped_to_configured_https_origins() {
        let trusted: std::collections::HashSet<String> =
            [https_origin("https://registry.example.invalid/v1/registry").unwrap()].into();
        for (url, expected) in [
            ("https://registry.example.invalid/v1/registry", true),
            ("https://REGISTRY.example.invalid/v1/registry/", true),
            ("https://registry.example.invalid:443/other", true),
            ("http://registry.example.invalid/v1/registry", false),
            ("https://registry.example.invalid.evil.invalid/v1", false),
            ("https://registry.example.invalid:8443/v1", false),
            ("https://evil.invalid/v1/registry", false),
            ("not a url", false),
        ] {
            let allowed = https_origin(url).is_some_and(|o| trusted.contains(&o));
            assert_eq!(allowed, expected, "{url}");
        }
        let tmp = tempfile::TempDir::new().unwrap();
        assert!(
            ApiRegistry::with_auth_token("x", "http://registry.example.invalid", Some("t"))
                .is_err()
        );
        RegistrySet::from_configs_with_auth(
            &[api(
                "tumbletrove",
                "https://registry.example.invalid/v1/registry",
            )],
            tmp.path(),
            Some("fake-test-token-not-a-secret"),
        )
        .unwrap();
    }

    mod token_scope_properties {
        use super::super::https_origin;
        use proptest::prelude::*;

        const TRUSTED: &str = "registry.example.invalid";

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(1024))]

            /// The token goes to a URL exactly when it is https on the
            /// trusted host (ASCII case aside) at the default port, whatever
            /// user info, path, query or fragment it carries. Look-alike
            /// hosts, the trusted name in user info or after the host, other
            /// ports and plain http never get it.
            #[test]
            fn the_token_goes_only_to_the_trusted_origin(
                scheme in prop::sample::select(vec!["https", "HTTPS", "http"]),
                userinfo in prop::sample::select(vec!["", "u@", "u:p@", "registry.example.invalid@"]),
                host in prop::sample::select(vec![
                    TRUSTED,
                    "Registry.Example.INVALID",
                    "registry.example.invalid.evil.invalid",
                    "evil-registry.example.invalid",
                    "registry.example.invalid.",
                    "evil.invalid",
                ]),
                port in prop::sample::select(vec!["", ":443", ":8443"]),
                suffix in prop::sample::select(vec![
                    "",
                    "/v1/registry",
                    "#@registry.example.invalid",
                    "?h=registry.example.invalid",
                    "\\@registry.example.invalid",
                    "/@registry.example.invalid",
                ]),
            ) {
                let trusted: std::collections::HashSet<String> =
                    [https_origin(&format!("https://{TRUSTED}/v1/registry")).unwrap()].into();
                let url = format!("{scheme}://{userinfo}{host}{port}{suffix}");
                let allowed = https_origin(&url).is_some_and(|o| trusted.contains(&o));
                let expected = scheme.eq_ignore_ascii_case("https")
                    && host.eq_ignore_ascii_case(TRUSTED)
                    && matches!(port, "" | ":443");
                prop_assert_eq!(allowed, expected, "{}", url);
            }
        }
    }
}
