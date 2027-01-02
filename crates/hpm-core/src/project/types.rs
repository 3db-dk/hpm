//! Public data types returned by
//! [`ProjectManager`](crate::project::ProjectManager) operations.

use crate::lock::LockedSource;
use crate::storage::InstalledPackage;

/// A dependency recorded in the project's `.hpm/packages/` directory.
///
/// `installed_package` is `None` when the recorded package is missing from
/// the global store (a stale Houdini manifest or a removed package) — that
/// desync is represented explicitly rather than with placeholder values.
#[derive(Debug, Clone)]
pub struct ProjectDependency {
    pub name: String,
    pub installed_package: Option<InstalledPackage>,
}

/// Per-dependency record returned from `sync_dependencies`, carrying the
/// install path plus the metadata a lockfile needs.
///
/// `checksum` and `source` are `Option` because a sync that short-circuits
/// on the CAS (already-installed package) doesn't re-fetch from the
/// registry, so it has no fresh checksum and (for `Registry` specs) no
/// fresh URL to record. Callers wanting lockfile fidelity can backfill
/// those `None` fields from a prior lockfile entry.
#[derive(Debug, Clone)]
pub struct InstallOutcome {
    pub package: InstalledPackage,
    /// Tree hash of the installed package ([`crate::tree_hash::hash_tree`],
    /// what hpm.lock records and `LockFile::verify_checksums` recomputes) —
    /// `Some` when the dep was freshly fetched, `None` for path deps and
    /// short-circuited CAS hits.
    pub checksum: Option<String>,
    /// Lockfile source — `Some` when we know the URL (fresh fetch or `Url`
    /// spec) or for path deps, `None` for `Registry` short-circuits.
    pub source: Option<LockedSource>,
    /// Non-ignored symlinks or Windows junctions inside a path dependency's
    /// workspace that a dev copy skipped (for example a linked `bin/` folder
    /// whose contents are therefore missing from the copy). Always empty for
    /// registry/URL installs and link-mode dev installs.
    pub skipped_links: Vec<crate::packer::SkippedLink>,
}
