//! Installing packages into Houdini's per-user preferences directory.
//!
//! A global install makes a package load in every session of one Houdini
//! version, with no project and no launcher wiring. It reuses the project
//! install path — same registries, same resolver
//! ([`crate::registry::closure::select_closed`]), same CAS, same venvs, same
//! manifest emitter — and differs in three ways:
//!
//! 1. **Where the manifests go.** Into Houdini's user `packages/` directory
//!    instead of `<project>/.hpm/packages/`.
//! 2. **What decides the set.** A project's set is the packages its
//!    `hpm.toml` lists and everything their versions require. A Houdini
//!    version's global set is the packages `hpm global add` was asked for
//!    and everything their versions require, and it changes one command at
//!    a time: an add keeps every installed version that still fits and
//!    moves only the package named and the packages it requires ([`add`]);
//!    a remove takes away the package named and the packages only it
//!    needed ([`remove`]).
//! 3. **What may be deleted there.** The project installer owns its output
//!    directory and sweeps anything it doesn't recognise. Houdini's user
//!    packages directory is not ours: it holds files from SideFX, other
//!    tools, and the user. Nothing here scans that directory to decide what
//!    to delete — every removal is driven off the ledger and touches only
//!    files hpm recorded writing. See [`ledger`].
//!
//! The manifests go into Houdini's own user packages folder for the version
//! ([`add`], [`list`], [`remove`]), or into a packages folder the caller
//! chooses, such as a studio folder on `HOUDINI_PACKAGE_DIR`
//! ([`add_to_folder`], [`list_folder`], [`remove_from_folder`]). A chosen
//! folder has a ledger of its own, keyed by the folder ([`folder_key`]), and
//! holds the set of one Houdini line: the version still decides which
//! package versions fit and which Python the environments are built for.
//! Houdini only loads a chosen folder's manifests when that folder is on its
//! package search path (`HOUDINI_PACKAGE_DIR`); hpm does not put it there.

mod folder;
pub mod ledger;

pub use folder::{absolute_folder, folder_key, resolved_folder, same_folder};

#[cfg(test)]
mod deps_tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use hpm_package::{DependencySpec, IoOp, PackageManifest, PackagePath, atomic_write};
use indexmap::IndexMap;
use thiserror::Error;
use tracing::{debug, info, warn};

use crate::archive_fetcher::ArchiveFetcher;
use crate::houdini_prefs::{HoudiniPrefsError, HoudiniVersion, user_packages_dir};
use crate::project::houdini_emit::build_houdini_package;
use crate::registry::closure::{self, Candidates, ClosureError, Unsupplied, VersionSource};
use crate::registry::requirement::VersionRequirement;
use crate::registry::solve::{HoudiniTarget, Selection};
use crate::registry::{RegistryEntry, RegistryError, RegistrySet};
use crate::storage::{InstalledPackage, StorageManager};
use ledger::{GlobalEntry, Ledger, LedgerError, LedgerFolder};

/// Where a set of global installs goes: Houdini's own user packages folder
/// for one version, or a packages folder the caller chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GlobalPlace {
    UserPrefs(HoudiniVersion),
    Folder(PathBuf),
}

impl std::fmt::Display for GlobalPlace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UserPrefs(version) => write!(f, "for Houdini {version}"),
            Self::Folder(dir) => write!(f, "in {}", dir.display()),
        }
    }
}

#[derive(Debug, Error)]
pub enum GlobalError {
    #[error(transparent)]
    Io(#[from] IoOp),

    #[error(transparent)]
    Ledger(#[from] LedgerError),

    #[error(transparent)]
    Prefs(#[from] HoudiniPrefsError),

    #[error("'{name}' is not a package identifier. Use the scoped 'creator/slug' form.")]
    InvalidName { name: String },

    #[error("Failed to resolve '{name}' from the configured registries: {source}")]
    Resolution {
        name: String,
        #[source]
        source: Box<RegistryError>,
    },

    #[error(
        "No registries are configured, so '{name}' cannot be resolved. \
         Add one with `hpm registry add <url> --name <alias>`."
    )]
    NoRegistries { name: String },

    #[error(
        "{name} {version} declares Houdini compatibility '{declared}', which does not \
         include Houdini {target}. Installing it would write a manifest that Houdini \
         silently ignores. Pick a version that supports {target}, or install into a \
         Houdini version the package supports."
    )]
    Incompatible {
        name: String,
        version: String,
        declared: String,
        target: HoudiniVersion,
    },

    /// No version of the package asked for fits together with the packages
    /// it requires and the packages already installed globally for this
    /// Houdini. Nothing was written.
    #[error(
        "'{name}' cannot be installed globally {place} together with the packages it \
         requires and the packages already installed there: {source}"
    )]
    Unsatisfiable {
        name: String,
        place: GlobalPlace,
        #[source]
        source: Box<ClosureError>,
    },

    /// The requirements of a package already installed globally cannot be
    /// read, so an add cannot tell whether a change would break it.
    #[error(
        "Cannot tell what '{name}' {version}, installed globally, requires: its store copy \
         at {} has no readable hpm.toml and no configured registry lists that version. \
         Reinstall it with `hpm global add {name}@{version}`, or remove it with \
         `hpm global remove {name}`.",
        .install_path.display()
    )]
    UnknownRequirements {
        name: String,
        version: String,
        install_path: PathBuf,
    },

    #[error("'{name}' is not installed globally {place}.")]
    NotInstalled { name: String, place: GlobalPlace },

    /// Another global install still requires the package a remove named.
    #[error(
        "'{name}' is required by {}, installed globally {place}. Remove {} first.",
        .dependents.join(", "),
        it_or_them(.dependents)
    )]
    StillRequired {
        name: String,
        place: GlobalPlace,
        dependents: Vec<String>,
    },

    /// The folder chosen for a folder install is Houdini's own user packages
    /// folder for a version, which has a ledger of its own.
    #[error(
        "{} is the user packages folder of Houdini {version}. Install there by \
         Houdini version (`hpm global add <package> --houdini {version}`), not as a \
         chosen folder.",
        .dir.display()
    )]
    FolderIsUserPrefs {
        dir: PathBuf,
        version: HoudiniVersion,
    },

    /// Houdini's user packages folder for the version already holds a chosen
    /// folder's installs (`HOUDINI_USER_PREF_DIR` changed since).
    #[error(
        "Houdini {version}'s user packages folder {} holds installs made into it as a \
         chosen folder. Manage them with `--folder {}`.",
        .dir.display(),
        .dir.display()
    )]
    UserPrefsIsFolder {
        dir: PathBuf,
        version: HoudiniVersion,
    },

    /// A chosen folder holds another Houdini line's set.
    #[error(
        "{} holds global installs chosen for Houdini {held}. A folder holds the set of \
         one Houdini line: remove those first, or choose another folder for Houdini \
         {asked}.",
        .dir.display()
    )]
    FolderHoldsOtherHoudini {
        dir: PathBuf,
        held: String,
        asked: HoudiniVersion,
    },

    #[error(
        "The global ledger records '{name}' as manifest file '{manifest_file}', which is \
         not a filename hpm would have written. Refusing to delete it — a manifest name \
         must be a single `hpm-*.json` component inside Houdini's packages directory. \
         Fix or remove that ledger entry by hand."
    )]
    UnsafeLedgerEntry { name: String, manifest_file: String },

    #[error(transparent)]
    Project(#[from] Box<crate::project::ProjectError>),

    #[error("Failed to serialize the Houdini manifest for {path}: {source}")]
    ManifestSerialize {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

fn it_or_them(names: &[String]) -> &'static str {
    if names.len() == 1 { "it" } else { "them" }
}

/// Filename hpm writes into Houdini's user packages directory.
///
/// The `hpm-` prefix marks the file as hpm-owned, so a human reading that
/// directory can tell at a glance which files are managed. The identity part
/// is the same `creator.slug` stem used for project manifests, so two
/// creators sharing a slug do not collide here either.
pub fn manifest_file_name(package: &PackagePath) -> String {
    format!("hpm-{}.json", package.file_stem())
}

/// Accept `candidate` only if it is a bare filename hpm itself could have
/// written: one path component, no separators, no `..`, `hpm-` prefixed and
/// `.json` suffixed.
///
/// Guards the operations in this module that delete: a ledger entry is
/// user-editable data, and joining an absolute or `..`-bearing string onto
/// the packages directory would reach outside it.
fn safe_manifest_file_name(candidate: &str) -> Option<&str> {
    if !candidate.starts_with("hpm-") || !candidate.ends_with(".json") {
        return None;
    }
    // One `Normal` component and nothing else — rejects `/abs/path`,
    // `../escape`, `a/b`, `.`, and (on Windows) `C:` prefixes.
    let mut components = Path::new(candidate).components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(only)), None) if only == candidate => Some(candidate),
        _ => None,
    }
}

/// A globally installed package, as reported by [`list`].
#[derive(Debug, Clone)]
pub struct GlobalInstall {
    pub package: String,
    pub version: String,
    pub registry: Option<String>,
    pub manifest_path: PathBuf,
    pub install_path: PathBuf,
    /// False when the manifest hpm recorded writing is no longer on disk —
    /// deleted by hand, or by a Houdini reinstall. Reported rather than
    /// silently repaired so the user knows the ledger and disk disagree.
    pub manifest_present: bool,
    /// False for a package installed only because other global installs
    /// require it ([`GlobalEntry::explicit`]).
    pub explicit: bool,
    /// The global installs that require this package, by scoped name,
    /// sorted ([`GlobalEntry::required_by`]).
    pub required_by: Vec<String>,
}

impl GlobalInstall {
    fn of(package: &PackagePath, entry: &GlobalEntry, packages_dir: &Path) -> Self {
        let manifest_path = packages_dir.join(&entry.manifest_file);
        Self {
            package: package.to_string(),
            version: entry.version.clone(),
            registry: entry.registry.clone(),
            manifest_present: manifest_path.exists(),
            manifest_path,
            install_path: entry.install_path.clone(),
            explicit: entry.explicit,
            required_by: entry.required_by.iter().map(ToString::to_string).collect(),
        }
    }
}

/// What [`add`] changed.
#[derive(Debug, Clone)]
pub struct GlobalAdd {
    /// The package asked for.
    pub package: GlobalInstall,
    /// The other packages this add wrote a manifest for: packages the one
    /// asked for requires, directly or through each other, that were not
    /// installed, were installed at a version a requirement does not accept,
    /// or had lost their manifest.
    pub dependencies: Vec<DependencyChange>,
    /// Packages that were installed only because others required them, and
    /// that nothing requires after this add (the package asked for moved to
    /// a version that no longer needs them). Their manifests are deleted.
    pub removed: Vec<GlobalInstall>,
}

/// One package [`add`] installed besides the one asked for.
#[derive(Debug, Clone)]
pub struct DependencyChange {
    pub install: GlobalInstall,
    /// The version that was installed globally before, if any.
    pub previous_version: Option<String>,
}

/// What [`remove`] deleted.
#[derive(Debug, Clone)]
pub struct GlobalRemove {
    /// The manifest of the package named.
    pub manifest_path: PathBuf,
    /// Packages that were installed only because others required them and
    /// that nothing still installed requires, removed with it.
    pub dependencies: Vec<GlobalInstall>,
}

/// A chosen packages folder with global installs, as reported by
/// [`folders`].
#[derive(Debug, Clone)]
pub struct GlobalFolder {
    /// The folder, as the last add into it named it.
    pub packages_dir: PathBuf,
    /// The Houdini line its set was chosen for.
    pub houdini: HoudiniVersion,
    /// The manifest files hpm recorded writing there, by file name.
    pub manifest_files: Vec<String>,
}

/// One set of global installs: its ledger under `hpm_home`, and the
/// directory its manifests go into. For Houdini's user packages folder the
/// public functions resolve `packages_dir` from the platform's Houdini
/// preferences ([`user_packages_dir`]); tests hand in a temporary one.
struct Target<'a> {
    hpm_home: &'a Path,
    packages_dir: &'a Path,
    /// The Houdini line the set is chosen for. A folder's list and remove do
    /// not need one, and pass the one its ledger records.
    version: HoudiniVersion,
    /// Keyed by `packages_dir` (a chosen folder) rather than by `version`.
    folder: bool,
}

impl Target<'_> {
    fn ledger_path(&self) -> Result<PathBuf, GlobalError> {
        if self.folder {
            Ok(Ledger::path_for_folder(
                self.hpm_home,
                &folder_key(self.packages_dir)?,
            ))
        } else {
            Ok(Ledger::path_for(self.hpm_home, self.version))
        }
    }

    fn place(&self) -> GlobalPlace {
        if self.folder {
            GlobalPlace::Folder(self.packages_dir.to_path_buf())
        } else {
            GlobalPlace::UserPrefs(self.version)
        }
    }

    /// What a folder ledger records about its folder after an add.
    fn ledger_folder(&self) -> Option<LedgerFolder> {
        self.folder.then(|| LedgerFolder {
            packages_dir: self.packages_dir.to_path_buf(),
            houdini: self.version.as_dir_component(),
        })
    }

    fn houdini(&self) -> HoudiniTarget {
        HoudiniTarget {
            major: self.version.major,
            minor: self.version.minor,
            build: self.version.build,
        }
    }

    /// The path the ledger records `entry`'s manifest at, refusing a name hpm
    /// could not have written.
    fn recorded_manifest(
        &self,
        package: &PackagePath,
        entry: &GlobalEntry,
    ) -> Result<PathBuf, GlobalError> {
        // The ledger is a plain JSON file the user can edit, and `Path::join`
        // with an absolute or `..`-bearing component escapes the base
        // directory. Deleting outside Houdini's packages directory is exactly
        // what this module promises never to do, so the recorded name must be
        // a bare filename hpm could itself have written.
        let file_name = safe_manifest_file_name(&entry.manifest_file).ok_or_else(|| {
            GlobalError::UnsafeLedgerEntry {
                name: package.as_str().to_string(),
                manifest_file: entry.manifest_file.clone(),
            }
        })?;
        Ok(self.packages_dir.join(file_name))
    }
}

/// Everything installed globally for one Houdini version.
pub fn list(hpm_home: &Path, version: HoudiniVersion) -> Result<Vec<GlobalInstall>, GlobalError> {
    let packages_dir = user_packages_dir(version)?;
    list_in(&Target {
        hpm_home,
        packages_dir: &packages_dir,
        version,
        folder: false,
    })
}

/// Everything installed globally into the chosen packages folder `dir`
/// (any spelling of it, see [`folder_key`]). Empty when nothing is.
pub fn list_folder(hpm_home: &Path, dir: &Path) -> Result<Vec<GlobalInstall>, GlobalError> {
    let packages_dir = absolute_folder(dir)?;
    let ledger = Ledger::load(&Ledger::path_for_folder(
        hpm_home,
        &folder_key(&packages_dir)?,
    ))?;
    Ok(ledger
        .iter()
        .map(|(name, entry)| GlobalInstall::of(name, entry, &packages_dir))
        .collect())
}

/// Every chosen packages folder that holds global installs, with the
/// manifest files hpm wrote there: what an application launching Houdini
/// needs to keep them out of a session when the folder is on its package
/// search path. Sorted by folder.
pub fn folders(hpm_home: &Path) -> Result<Vec<GlobalFolder>, GlobalError> {
    let dir = hpm_home.join("global");
    let read_dir = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(IoOp::wrap("read global ledger directory", &dir, e).into()),
    };
    let mut found = Vec::new();
    for dir_entry in read_dir {
        let path = dir_entry
            .map_err(|e| IoOp::wrap("read global ledger directory", &dir, e))?
            .path();
        if !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(Ledger::is_folder_ledger_name)
        {
            continue;
        }
        let ledger = Ledger::load(&path)?;
        let Some(folder) = ledger.folder.as_ref() else {
            continue;
        };
        if ledger.packages.is_empty() {
            continue;
        }
        let Ok(houdini) = HoudiniVersion::parse(&folder.houdini) else {
            warn!(
                "Global ledger {} names Houdini '{}', which is not a version; passed over",
                path.display(),
                folder.houdini
            );
            continue;
        };
        found.push(GlobalFolder {
            packages_dir: folder.packages_dir.clone(),
            houdini,
            manifest_files: ledger
                .iter()
                .map(|(_, e)| e.manifest_file.clone())
                .collect(),
        });
    }
    found.sort_by(|a, b| a.packages_dir.cmp(&b.packages_dir));
    Ok(found)
}

fn list_in(target: &Target<'_>) -> Result<Vec<GlobalInstall>, GlobalError> {
    let ledger = Ledger::load(&target.ledger_path()?)?;
    Ok(ledger
        .iter()
        .map(|(name, entry)| GlobalInstall::of(name, entry, target.packages_dir))
        .collect())
}

/// Remove a global install: delete the manifest hpm wrote, drop the ledger
/// entry, and do the same for every package that was installed only because
/// others required it and that nothing still installed requires.
///
/// A package another global install still requires is not removed: the
/// error names the packages that require it.
///
/// Only the exact files named in the ledger are deleted. The CAS bytes stay —
/// they may be shared with a project, and `hpm clean` is the one command that
/// removes store content.
pub fn remove(
    hpm_home: &Path,
    version: HoudiniVersion,
    package: &PackagePath,
) -> Result<GlobalRemove, GlobalError> {
    let packages_dir = user_packages_dir(version)?;
    remove_in(
        &Target {
            hpm_home,
            packages_dir: &packages_dir,
            version,
            folder: false,
        },
        package,
    )
}

/// [`remove`], from the chosen packages folder `dir`.
pub fn remove_from_folder(
    hpm_home: &Path,
    dir: &Path,
    package: &PackagePath,
) -> Result<GlobalRemove, GlobalError> {
    let packages_dir = absolute_folder(dir)?;
    let ledger = Ledger::load(&Ledger::path_for_folder(
        hpm_home,
        &folder_key(&packages_dir)?,
    ))?;
    // Only messages read the version of a remove.
    let version = ledger
        .folder
        .as_ref()
        .and_then(|f| HoudiniVersion::parse(&f.houdini).ok())
        .unwrap_or(HoudiniVersion {
            major: 0,
            minor: 0,
            build: None,
        });
    remove_in(
        &Target {
            hpm_home,
            packages_dir: &packages_dir,
            version,
            folder: true,
        },
        package,
    )
}

fn remove_in(target: &Target<'_>, package: &PackagePath) -> Result<GlobalRemove, GlobalError> {
    let ledger_path = target.ledger_path()?;
    let ledger = Ledger::load(&ledger_path)?;
    if ledger.get(package).is_none() {
        return Err(GlobalError::NotInstalled {
            name: package.as_str().to_string(),
            place: target.place(),
        });
    }

    // What stays: every other package asked for, and everything those
    // require, directly or through each other.
    let requires = requirement_graph(&ledger);
    let roots = ledger
        .iter()
        .filter(|(p, e)| e.explicit && *p != package)
        .map(|(p, _)| p.clone());
    let keep = reachable_from(roots, &requires);
    if keep.contains(package) {
        return Err(GlobalError::StillRequired {
            name: package.as_str().to_string(),
            place: target.place(),
            dependents: keep
                .iter()
                .filter(|p| requires.get(*p).is_some_and(|r| r.contains(package)))
                .map(ToString::to_string)
                .collect(),
        });
    }

    // Every name is checked before anything is deleted, so a hand-edited
    // entry stops the remove with nothing changed.
    let mut gone: Vec<(PackagePath, PathBuf)> = Vec::new();
    for (p, entry) in ledger.iter().filter(|(p, _)| !keep.contains(*p)) {
        gone.push((p.clone(), target.recorded_manifest(p, entry)?));
    }

    let mut next = Ledger {
        folder: ledger.folder.clone(),
        ..Ledger::default()
    };
    for (p, entry) in ledger.iter().filter(|(p, _)| keep.contains(*p)) {
        let required_by = keep
            .iter()
            .filter(|q| requires.get(*q).is_some_and(|r| r.contains(p)))
            .cloned()
            .collect();
        next.insert(
            p,
            GlobalEntry {
                required_by,
                ..entry.clone()
            },
        );
    }

    let mut journal = Journal::default();
    let committed = (|| {
        for (_, path) in &gone {
            journal.delete(path)?;
        }
        if target.folder && next.packages.is_empty() {
            // An emptied folder ledger goes, and with it the Houdini line
            // the folder was held for.
            match std::fs::remove_file(&ledger_path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(IoOp::wrap("remove global ledger", &ledger_path, e).into());
                }
            }
        } else {
            next.save(&ledger_path)?;
        }
        Ok::<(), GlobalError>(())
    })();
    if let Err(e) = committed {
        journal.undo();
        return Err(e);
    }

    let mut removed = GlobalRemove {
        manifest_path: PathBuf::new(),
        dependencies: Vec::new(),
    };
    for (p, path) in gone {
        if &p == package {
            removed.manifest_path = path;
        } else if let Some(entry) = ledger.get(&p) {
            info!(
                "Removed {}@{}, which only {} required",
                p,
                entry.version,
                package.as_str()
            );
            removed
                .dependencies
                .push(GlobalInstall::of(&p, entry, target.packages_dir));
        }
    }
    Ok(removed)
}

/// Which installed packages each installed package requires: what its store
/// copy's `hpm.toml` asks for, and what the ledger records
/// ([`GlobalEntry::required_by`]). Both, so that a ledger an older hpm wrote,
/// which records nothing, still shows a requirement its packages declare,
/// and a store copy that cannot be read does not hide one the ledger knows.
fn requirement_graph(ledger: &Ledger) -> BTreeMap<PackagePath, BTreeSet<PackagePath>> {
    let mut graph: BTreeMap<PackagePath, BTreeSet<PackagePath>> = BTreeMap::new();
    for (p, entry) in ledger.iter() {
        for r in &entry.required_by {
            if r != p && ledger.get(r).is_some() {
                graph.entry(r.clone()).or_default().insert(p.clone());
            }
        }
        let Ok(manifest) = PackageManifest::from_path(&entry.install_path.join("hpm.toml")) else {
            continue;
        };
        for dep in closure::registry_requirements(&manifest) {
            if let Ok(d) = PackagePath::new(dep.name)
                && &d != p
                && ledger.get(&d).is_some()
            {
                graph.entry(p.clone()).or_default().insert(d);
            }
        }
    }
    graph
}

/// `roots` and everything they require in `graph`, directly or through each
/// other.
fn reachable_from(
    roots: impl IntoIterator<Item = PackagePath>,
    graph: &BTreeMap<PackagePath, BTreeSet<PackagePath>>,
) -> BTreeSet<PackagePath> {
    let mut reached = BTreeSet::new();
    let mut queue: Vec<PackagePath> = roots.into_iter().collect();
    while let Some(p) = queue.pop() {
        if let Some(next) = graph.get(&p) {
            queue.extend(next.iter().filter(|n| !reached.contains(*n)).cloned());
        }
        reached.insert(p);
    }
    reached
}

/// Check a package against the Houdini version it is being installed for.
///
/// A manifest whose `enable` expression evaluates false loads nothing and
/// says nothing, so an incompatible install would look like it worked and
/// then do nothing at all. A package that declares no range is compatible
/// with everything by construction — the emitted manifest carries no
/// `enable` clause — so there is nothing to check.
pub fn check_compatible(
    manifest: &PackageManifest,
    target: HoudiniVersion,
) -> Result<(), GlobalError> {
    let Some(range) = manifest.compat.houdini.as_ref() else {
        return Ok(());
    };
    if range.matches_version(target.major, target.minor, target.build) {
        return Ok(());
    }
    Err(GlobalError::Incompatible {
        name: manifest.package.identifier().to_string(),
        version: manifest.package.version.clone(),
        declared: range.as_str().to_string(),
        target,
    })
}

/// Install `name` globally for one Houdini version, with every package its
/// version requires, directly or through each other.
///
/// The set is chosen the way a project sync chooses one
/// ([`closure::select_closed`], through the configured registries; the
/// `registry` pin applies to `name` alone, as a dependency's `registry` key
/// does in a manifest). The packages already installed globally for this
/// Houdini take part at the versions installed: those asked for by name are
/// kept, those installed for another package are kept while something
/// requires them. `name` gets the newest version `version_req` admits for
/// which a set fits, and when that version requires a newer version of an
/// installed package, the package moves to the newest version that fits,
/// provided every other installed package's requirements still hold. Only
/// the packages that have to move do; a package `name` cannot come to
/// require never moves, and none moves to an older version. When nothing
/// fits, the add fails, naming the packages that disagree.
///
/// Every package of the set that is not already installed at its chosen
/// version gets its own install: fetched into the shared CAS (or reused from
/// it), checked against the Houdini version, its Python dependencies
/// resolved, and its own manifest written into Houdini's user packages
/// directory. The ledger records which packages were asked for and which
/// packages require each one. A package that was installed only for others
/// and that nothing requires any more is removed.
///
/// Every check runs before anything is written: a rejected install (no set
/// fits, a package of the set does not support this Houdini, a fetch or a
/// Python resolution fails) leaves the manifests and the ledger as they
/// were. A write that fails part way puts back the files already written.
pub async fn add(
    config: &hpm_config::Config,
    storage: &StorageManager,
    fetcher: &ArchiveFetcher,
    registries: &RegistrySet,
    version: HoudiniVersion,
    name: &str,
    version_req: &str,
    registry: Option<&str>,
) -> Result<GlobalAdd, GlobalError> {
    let packages_dir = user_packages_dir(version)?;
    let hpm_home = &config.storage.home_dir;
    // A folder chosen earlier that has since become this version's user
    // packages folder: two ledgers would claim the same files.
    let as_folder = Ledger::load(&Ledger::path_for_folder(
        hpm_home,
        &folder_key(&packages_dir)?,
    ))?;
    if !as_folder.packages.is_empty() {
        return Err(GlobalError::UserPrefsIsFolder {
            dir: packages_dir,
            version,
        });
    }
    let target = Target {
        hpm_home,
        packages_dir: &packages_dir,
        version,
        folder: false,
    };
    add_with(
        config,
        storage,
        fetcher,
        registries,
        &target,
        name,
        version_req,
        registry,
    )
    .await
}

/// [`add`], into the chosen packages folder `dir` rather than Houdini's user
/// packages folder: a studio folder on `HOUDINI_PACKAGE_DIR`, say. The
/// folder is created when missing.
///
/// `version` is the Houdini line the set is chosen for, as in [`add`]: the
/// versions that fit, and the Python the environments are built for. A
/// folder holds one line's set, so an add for another line than the one the
/// folder holds fails until its installs are removed. Houdini's own user
/// packages folder of a version with global installs cannot be chosen: it
/// has its ledger by version.
#[allow(clippy::too_many_arguments)]
pub async fn add_to_folder(
    config: &hpm_config::Config,
    storage: &StorageManager,
    fetcher: &ArchiveFetcher,
    registries: &RegistrySet,
    dir: &Path,
    version: HoudiniVersion,
    name: &str,
    version_req: &str,
    registry: Option<&str>,
) -> Result<GlobalAdd, GlobalError> {
    let packages_dir = absolute_folder(dir)?;
    let hpm_home = &config.storage.home_dir;
    for v in user_prefs_versions(hpm_home, version)? {
        if let Ok(own) = user_packages_dir(v)
            && same_folder(&own, &packages_dir)
        {
            return Err(GlobalError::FolderIsUserPrefs {
                dir: packages_dir,
                version: v,
            });
        }
    }
    let target = Target {
        hpm_home,
        packages_dir: &packages_dir,
        version,
        folder: true,
    };
    add_with(
        config,
        storage,
        fetcher,
        registries,
        &target,
        name,
        version_req,
        registry,
    )
    .await
}

/// `version`, and every Houdini line with a user-packages ledger: the
/// folders a chosen folder must not be.
fn user_prefs_versions(
    hpm_home: &Path,
    version: HoudiniVersion,
) -> Result<BTreeSet<HoudiniVersion>, GlobalError> {
    let mut versions = BTreeSet::from([HoudiniVersion {
        build: None,
        ..version
    }]);
    let dir = hpm_home.join("global");
    let read_dir = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(versions),
        Err(e) => return Err(IoOp::wrap("read global ledger directory", &dir, e).into()),
    };
    for dir_entry in read_dir.flatten() {
        let name = dir_entry.file_name();
        let Some(v) = name
            .to_str()
            .filter(|n| !Ledger::is_folder_ledger_name(n))
            .and_then(|n| n.strip_prefix("houdini-")?.strip_suffix(".json"))
            .and_then(|v| HoudiniVersion::parse(v).ok())
        else {
            continue;
        };
        if !Ledger::load(&dir_entry.path())?.packages.is_empty() {
            versions.insert(v);
        }
    }
    Ok(versions)
}

#[allow(clippy::too_many_arguments)]
async fn add_with(
    config: &hpm_config::Config,
    storage: &StorageManager,
    fetcher: &ArchiveFetcher,
    registries: &RegistrySet,
    target: &Target<'_>,
    name: &str,
    version_req: &str,
    registry: Option<&str>,
) -> Result<GlobalAdd, GlobalError> {
    let python = crate::python::PythonHome::for_storage(&config.storage);
    let tools = Tools {
        storage,
        fetcher,
        registries,
        python: &python,
    };
    add_in(target, &tools, name, version_req, registry).await
}

/// What an add installs with.
struct Tools<'a> {
    storage: &'a StorageManager,
    fetcher: &'a ArchiveFetcher,
    registries: &'a RegistrySet,
    python: &'a crate::python::PythonHome,
}

/// One package of the set an add chose.
struct Planned {
    path: PackagePath,
    version: String,
    /// The packages of the set this version requires.
    requires: BTreeSet<PackagePath>,
    explicit: bool,
    registry: Option<String>,
    before: Option<GlobalEntry>,
    /// Install it and write its manifest: it is the package asked for, it
    /// was not installed at this version, or its manifest is gone.
    write: bool,
}

async fn add_in(
    target: &Target<'_>,
    tools: &Tools<'_>,
    name: &str,
    version_req: &str,
    registry: Option<&str>,
) -> Result<GlobalAdd, GlobalError> {
    let package = PackagePath::new(name).map_err(|_| GlobalError::InvalidName {
        name: name.to_string(),
    })?;
    let ledger_path = target.ledger_path()?;
    let ledger = Ledger::load(&ledger_path)?;
    if let Some(held) = ledger
        .folder
        .as_ref()
        .filter(|_| !ledger.packages.is_empty())
        && HoudiniVersion::parse(&held.houdini)
            .is_ok_and(|h| (h.major, h.minor) != (target.version.major, target.version.minor))
    {
        return Err(GlobalError::FolderHoldsOtherHoudini {
            dir: target.packages_dir.to_path_buf(),
            held: held.houdini.clone(),
            asked: target.version,
        });
    }

    let requested = requested_candidates(tools.registries, name, version_req, registry).await?;
    let mut held = Vec::new();
    for (p, entry) in ledger.iter().filter(|(p, _)| **p != package) {
        held.push(Held::load(p, entry, tools.registries).await?);
    }

    let mut source = Remembered {
        inner: crate::project::RegistrySource {
            set: Some(tools.registries),
        },
        answers: HashMap::new(),
    };
    let selections = choose_set(
        &requested,
        &mut held,
        tools.registries,
        target.houdini(),
        &mut source,
    )
    .await
    .map_err(|source| GlobalError::Unsatisfiable {
        name: name.to_string(),
        place: target.place(),
        source: Box::new(source),
    })?;

    let plan = plan(target, &ledger, &package, registry, &selections)?;
    let installed = install_plan(target, tools, &plan).await?;
    let mut next = next_ledger(&plan, &installed);
    next.folder = target.ledger_folder();

    // The packages nothing requires any more, and the old file of a package
    // whose manifest name changed, go once the new manifests are in place.
    let mut deletions: Vec<PathBuf> = Vec::new();
    let mut orphans: Vec<(&PackagePath, &GlobalEntry)> = Vec::new();
    for (p, entry) in ledger.iter() {
        match next.get(p) {
            None => {
                deletions.push(target.recorded_manifest(p, entry)?);
                orphans.push((p, entry));
            }
            Some(now) if now.manifest_file != entry.manifest_file => {
                if let Ok(old) = target.recorded_manifest(p, entry) {
                    deletions.push(old);
                }
            }
            Some(_) => {}
        }
    }

    let mut journal = Journal::default();
    let committed = (|| {
        std::fs::create_dir_all(target.packages_dir).map_err(|e| {
            IoOp::wrap(
                "create Houdini user packages directory",
                target.packages_dir,
                e,
            )
        })?;
        for (path, bytes) in installed.values().map(|i| (&i.manifest_path, &i.bytes)) {
            journal.write(path, bytes)?;
        }
        for path in &deletions {
            journal.delete(path)?;
        }
        next.save(&ledger_path)?;
        Ok::<(), GlobalError>(())
    })();
    if let Err(e) = committed {
        journal.undo();
        return Err(e);
    }

    let install_of = |p: &Planned| {
        let entry = next
            .get(&p.path)
            .expect("every planned package is in the ledger");
        GlobalInstall::of(&p.path, entry, target.packages_dir)
    };
    let mut added = None;
    let mut dependencies = Vec::new();
    for p in &plan {
        if p.path == package {
            added = Some(install_of(p));
        } else if p.write {
            dependencies.push(DependencyChange {
                install: install_of(p),
                previous_version: p.before.as_ref().map(|b| b.version.clone()),
            });
        }
    }
    for p in plan.iter().filter(|p| p.write) {
        info!(
            "Globally installed {}@{} {}",
            p.path,
            p.version,
            target.place()
        );
    }
    let removed = orphans
        .into_iter()
        .map(|(p, entry)| {
            info!(
                "Removed {}@{}: no global install requires it any more",
                p, entry.version
            );
            GlobalInstall::of(p, entry, target.packages_dir)
        })
        .collect();
    Ok(GlobalAdd {
        package: added.expect("the package asked for is always chosen"),
        dependencies,
        removed,
    })
}

/// The versions of `name` the add may choose: the exact version asked for,
/// or every version the requirement admits.
async fn requested_candidates(
    registries: &RegistrySet,
    name: &str,
    version_req: &str,
    registry: Option<&str>,
) -> Result<Candidates, GlobalError> {
    if registries.is_empty() {
        return Err(GlobalError::NoRegistries {
            name: name.to_string(),
        });
    }
    let resolution = |source: RegistryError| GlobalError::Resolution {
        name: name.to_string(),
        source: Box::new(source),
    };
    let requirement = VersionRequirement::parse(version_req).map_err(|e| {
        resolution(RegistryError::ParseError(format!(
            "Invalid version requirement '{version_req}': {e}"
        )))
    })?;
    if let VersionRequirement::Exact(_) = requirement {
        // Looked up directly, so a yanked version can still be asked for by
        // name, and the registry picks the build for this host.
        let entry = registries
            .get_version_in(name, version_req.trim(), registry)
            .await
            .map_err(resolution)?;
        return Ok(Candidates {
            name: name.to_string(),
            pin: Some(entry.version.clone()),
            versions: vec![entry],
            on_disk: false,
        });
    }
    let versions: Vec<RegistryEntry> = registries
        .get_versions_in(name, registry)
        .await
        .map_err(resolution)?
        .into_iter()
        .filter(|e| semver::Version::parse(&e.version).is_ok_and(|v| requirement.matches(&v)))
        .collect();
    if versions.is_empty() {
        return Err(resolution(RegistryError::VersionNotFound {
            name: name.to_string(),
            version: version_req.to_string(),
        }));
    }
    Ok(Candidates {
        name: name.to_string(),
        pin: None,
        versions,
        on_disk: false,
    })
}

/// A package already installed globally, as an add's choice sees it.
struct Held {
    package: PackagePath,
    entry: GlobalEntry,
    /// The installed version, requiring what its store copy's `hpm.toml`
    /// requires.
    installed: RegistryEntry,
    /// Its newer versions, once an add has needed to look ([`Held::newer`]).
    newer: Option<Vec<RegistryEntry>>,
}

impl Held {
    /// What `entry` requires comes from its store copy, as a project sync
    /// reads a pinned package already in the store, and from the registry
    /// when that copy cannot be read.
    async fn load(
        package: &PackagePath,
        entry: &GlobalEntry,
        registries: &RegistrySet,
    ) -> Result<Self, GlobalError> {
        let installed = match PackageManifest::from_path(&entry.install_path.join("hpm.toml")) {
            Ok(manifest) => RegistryEntry {
                alt: Vec::new(),
                version: entry.version.clone(),
                ..closure::entry_of(package.as_str(), &manifest)
            },
            Err(e) => {
                debug!(
                    "The store copy of {}@{} is unreadable ({e}); asking the registry",
                    package, entry.version
                );
                registries
                    .get_version_in(package.as_str(), &entry.version, entry.registry.as_deref())
                    .await
                    .map_err(|_| GlobalError::UnknownRequirements {
                        name: package.to_string(),
                        version: entry.version.clone(),
                        install_path: entry.install_path.clone(),
                    })?
            }
        };
        Ok(Self {
            package: package.clone(),
            entry: entry.clone(),
            installed,
            newer: None,
        })
    }

    fn name(&self) -> &str {
        self.package.as_str()
    }

    /// The versions newer than the installed one, from the registry it was
    /// installed from (any, when it recorded none). A registry that cannot
    /// list them offers none, which keeps the package where it is.
    async fn newer(&mut self, registries: &RegistrySet) -> &[RegistryEntry] {
        if self.newer.is_none() {
            let installed = semver::Version::parse(&self.entry.version).ok();
            let listed = registries
                .get_versions_in(self.name(), self.entry.registry.as_deref())
                .await
                .unwrap_or_else(|e| {
                    warn!("Could not list the versions of {}: {e}", self.package);
                    Vec::new()
                });
            self.newer = Some(
                listed
                    .into_iter()
                    .filter(|e| {
                        semver::Version::parse(&e.version)
                            .is_ok_and(|v| installed.as_ref().is_some_and(|i| &v > i))
                    })
                    .collect(),
            );
        }
        self.newer.as_deref().unwrap_or_default()
    }

    /// Kept at the installed version.
    fn pinned(&self) -> Candidates {
        Candidates {
            name: self.name().to_string(),
            pin: Some(self.entry.version.clone()),
            versions: vec![self.installed.clone()],
            on_disk: false,
        }
    }

    /// Free to stay, or to move to a newer version.
    fn movable(&self) -> Candidates {
        let mut versions = vec![self.installed.clone()];
        versions.extend(self.newer.iter().flatten().cloned());
        Candidates {
            name: self.name().to_string(),
            pin: None,
            versions,
            on_disk: false,
        }
    }
}

/// [`crate::project::RegistrySource`], remembering each answer: an add may
/// choose several times, and asks the registries about each package once.
struct Remembered<'a> {
    inner: crate::project::RegistrySource<'a>,
    answers: HashMap<String, Result<Vec<RegistryEntry>, Unsupplied>>,
}

impl VersionSource for Remembered<'_> {
    async fn versions(&mut self, name: &str) -> Result<Vec<RegistryEntry>, Unsupplied> {
        if let Some(answer) = self.answers.get(name) {
            return answer.clone();
        }
        let answer = self.inner.versions(name).await;
        self.answers.insert(name.to_string(), answer.clone());
        answer
    }
}

/// Choose the set: the package asked for, the installed packages asked for,
/// and what those require.
///
/// The package asked for gets the newest of its versions that some set
/// fits, with every installed package it could come to require free to move
/// up: asking for a package means its newest version, not an older one that
/// happens to suit what is installed. Then, with it held at that version,
/// the installed packages move as little as they can: not at all when the
/// set fits them where they are; otherwise each in turn goes back to its
/// installed version whenever the set still fits with it there, so only the
/// packages that had to move do.
async fn choose_set(
    requested: &Candidates,
    held: &mut [Held],
    registries: &RegistrySet,
    houdini: HoudiniTarget,
    source: &mut Remembered<'_>,
) -> Result<Vec<Selection>, ClosureError> {
    let movable = could_require(requested, held, registries, source).await;
    let widest = choose(requested, held, &movable, houdini, source).await?;
    if movable.is_empty() {
        return Ok(widest);
    }
    // Selections come back with the listed packages first, and the package
    // asked for is listed first.
    let chosen = widest[0].clone();
    let requested = Candidates {
        pin: Some(chosen.version.clone()),
        versions: chosen.entry.iter().cloned().collect(),
        ..requested.clone()
    };
    let mut moving = BTreeSet::new();
    if let Ok(kept) = choose(&requested, held, &moving, houdini, source).await {
        return Ok(kept);
    }
    moving.clone_from(&movable);
    let mut best = widest;
    for name in &movable {
        moving.remove(name);
        match choose(&requested, held, &moving, houdini, source).await {
            Ok(selections) => best = selections,
            Err(_) => {
                moving.insert(name.clone());
            }
        }
    }
    info!(
        "Moving {} to newer versions: {} {} requires it",
        moving.iter().cloned().collect::<Vec<_>>().join(", "),
        requested.name,
        chosen.version
    );
    Ok(best)
}

/// One choice: the installed packages named in `moving` free to move up,
/// the rest held at their versions. Those asked for are listed like the
/// package asked for; those installed for others are offered, so they stay
/// exactly when something still requires them.
async fn choose(
    requested: &Candidates,
    held: &[Held],
    moving: &BTreeSet<String>,
    houdini: HoudiniTarget,
    source: &mut Remembered<'_>,
) -> Result<Vec<Selection>, ClosureError> {
    let mut listed = vec![requested.clone()];
    let mut supplied = Vec::new();
    for h in held {
        let candidates = if moving.contains(h.name()) {
            h.movable()
        } else {
            h.pinned()
        };
        if h.entry.explicit {
            listed.push(candidates);
        } else {
            supplied.push(candidates);
        }
    }
    closure::select_closed(&listed, &supplied, Some(houdini), source, |_| false).await
}

/// The installed packages that some version `requested` may take could
/// require, directly or through each other: the ones an add may move.
async fn could_require(
    requested: &Candidates,
    held: &mut [Held],
    registries: &RegistrySet,
    source: &mut Remembered<'_>,
) -> BTreeSet<String> {
    let deps_of = |versions: &[RegistryEntry]| -> Vec<String> {
        versions
            .iter()
            .flat_map(|e| e.deps.iter().map(|d| d.name.clone()))
            .collect()
    };
    let mut reached: BTreeSet<String> = BTreeSet::new();
    let mut queue = deps_of(&requested.versions);
    while let Some(name) = queue.pop() {
        if name == requested.name || !reached.insert(name.clone()) {
            continue;
        }
        match held.iter_mut().find(|h| h.name() == name) {
            Some(h) => {
                queue.extend(deps_of(std::slice::from_ref(&h.installed)));
                queue.extend(deps_of(h.newer(registries).await));
            }
            None => queue.extend(deps_of(&source.versions(&name).await.unwrap_or_default())),
        }
    }
    held.iter()
        .map(|h| h.name().to_string())
        .filter(|n| reached.contains(n))
        .collect()
}

/// The chosen set as the ledger will hold it, each package marked for
/// writing when it needs a new install.
fn plan(
    target: &Target<'_>,
    ledger: &Ledger,
    package: &PackagePath,
    registry: Option<&str>,
    selections: &[Selection],
) -> Result<Vec<Planned>, GlobalError> {
    let mut paths = Vec::with_capacity(selections.len());
    for sel in selections {
        paths.push(
            PackagePath::new(sel.name.as_str()).map_err(|_| GlobalError::InvalidName {
                name: sel.name.clone(),
            })?,
        );
    }
    let mut plan = Vec::with_capacity(selections.len());
    for (sel, path) in selections.iter().zip(&paths) {
        let before = ledger.get(path).cloned();
        let asked = path == package;
        let present = before.as_ref().is_some_and(|b| {
            b.version == sel.version && target.recorded_manifest(path, b).is_ok_and(|m| m.is_file())
        });
        let requires = sel
            .entry
            .iter()
            .flat_map(|e| e.deps.iter())
            .filter_map(|d| paths.iter().find(|p| p.as_str() == d.name))
            .filter(|d| *d != path)
            .cloned()
            .collect();
        plan.push(Planned {
            path: path.clone(),
            version: sel.version.clone(),
            requires,
            explicit: asked || before.as_ref().is_some_and(|b| b.explicit),
            registry: if asked {
                registry.map(str::to_string)
            } else {
                before.as_ref().and_then(|b| b.registry.clone())
            },
            write: asked || !present,
            before,
        });
    }
    Ok(plan)
}

/// A package of the set installed into the store, with the manifest bytes
/// that will go into Houdini's packages directory.
struct Installed {
    install_path: PathBuf,
    manifest_path: PathBuf,
    bytes: Vec<u8>,
}

/// Install every package of `plan` marked for writing — fetch or reuse its
/// store copy, check it supports the Houdini version, resolve its Python
/// dependencies — and render its manifest. Writes nothing into Houdini's
/// packages directory or the ledger: any failure here leaves both alone.
async fn install_plan(
    target: &Target<'_>,
    tools: &Tools<'_>,
    plan: &[Planned],
) -> Result<BTreeMap<PackagePath, Installed>, GlobalError> {
    let project = |e: crate::project::ProjectError| GlobalError::Project(Box::new(e));
    let all_installed = tools
        .storage
        .list_installed()
        .map_err(|e| project(e.into()))?;

    // Every package is fetched and checked before any Python work, so a
    // package that does not support this Houdini fails the add early.
    let mut fetched: Vec<(&Planned, InstalledPackage)> = Vec::new();
    for p in plan.iter().filter(|p| p.write) {
        let spec = DependencySpec::Registry {
            version: p.version.clone(),
            registry: p.registry.clone(),
            optional: false,
        };
        let outcome = crate::project::install_one_dep(
            tools.storage,
            tools.fetcher,
            Some(tools.registries),
            &all_installed,
            p.path.as_str(),
            &spec,
            None,
        )
        .await
        .map_err(project)?;
        check_compatible(&outcome.package.manifest, target.version)?;
        fetched.push((p, outcome.package));
    }

    let mut installed = BTreeMap::new();
    for (p, pkg) in fetched {
        let venv_site_packages = resolve_global_python(tools.python, &pkg, target.version).await?;
        // Identical to what a project install would emit — same builder, no
        // project-level [runtime] overrides, since there is no project.
        let houdini_package =
            build_houdini_package(&pkg, venv_site_packages.as_deref(), &IndexMap::new())
                .map_err(project)?;
        let manifest_path = target.packages_dir.join(manifest_file_name(&p.path));
        let bytes = serde_json::to_vec_pretty(&houdini_package).map_err(|source| {
            GlobalError::ManifestSerialize {
                path: manifest_path.clone(),
                source,
            }
        })?;
        installed.insert(
            p.path.clone(),
            Installed {
                install_path: pkg.install_path,
                manifest_path,
                bytes,
            },
        );
    }
    Ok(installed)
}

/// The ledger after the add: exactly the chosen set, each package recording
/// whether it was asked for and which packages of the set require it.
fn next_ledger(plan: &[Planned], installed: &BTreeMap<PackagePath, Installed>) -> Ledger {
    let mut next = Ledger::default();
    for p in plan {
        let (manifest_file, install_path) = match installed.get(&p.path) {
            Some(i) => (manifest_file_name(&p.path), i.install_path.clone()),
            None => {
                let before = p
                    .before
                    .as_ref()
                    .expect("a package not written was installed before");
                (before.manifest_file.clone(), before.install_path.clone())
            }
        };
        next.insert(
            &p.path,
            GlobalEntry {
                version: p.version.clone(),
                registry: p.registry.clone(),
                manifest_file,
                install_path,
                explicit: p.explicit,
                required_by: plan
                    .iter()
                    .filter(|q| q.requires.contains(&p.path))
                    .map(|q| q.path.clone())
                    .collect(),
            },
        );
    }
    next
}

/// The files an add or a remove changed in Houdini's packages directory,
/// with what each held before, so a failure part way puts every one back.
#[derive(Default)]
struct Journal {
    changed: Vec<(PathBuf, Option<Vec<u8>>)>,
}

impl Journal {
    fn read(path: &Path) -> Result<Option<Vec<u8>>, GlobalError> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(IoOp::wrap("read global Houdini manifest", path, e).into()),
        }
    }

    fn write(&mut self, path: &Path, bytes: &[u8]) -> Result<(), GlobalError> {
        let before = Self::read(path)?;
        atomic_write(path, bytes)?;
        self.changed.push((path.to_path_buf(), before));
        Ok(())
    }

    fn delete(&mut self, path: &Path) -> Result<(), GlobalError> {
        let Some(before) = Self::read(path)? else {
            // Already gone is success: the ledger entry is what is really
            // being cleared, and leaving it behind would make the package
            // permanently unremovable.
            warn!("Global manifest {} was already absent", path.display());
            return Ok(());
        };
        match std::fs::remove_file(path) {
            Ok(()) => debug!("Removed global manifest {}", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(IoOp::wrap("remove global Houdini manifest", path, e).into());
            }
        }
        self.changed.push((path.to_path_buf(), Some(before)));
        Ok(())
    }

    /// Put every changed file back as it was, newest change first.
    fn undo(self) {
        for (path, before) in self.changed.into_iter().rev() {
            let restored = match before {
                Some(bytes) => atomic_write(&path, bytes).map_err(|e| e.to_string()),
                None => std::fs::remove_file(&path).map_err(|e| e.to_string()),
            };
            if let Err(e) = restored {
                warn!("Could not restore {}: {e}", path.display());
            }
        }
    }
}

/// Resolve a globally installed package's Python dependencies into the shared
/// venv store, returning its `site-packages`.
///
/// The Houdini version drives the interpreter ABI. In a project this comes
/// from the root manifest's `[compat].houdini`; a global install has no root
/// manifest, so the `--houdini` target stands in. Getting this wrong would
/// build the venv against the wrong CPython and crash on import inside
/// Houdini.
async fn resolve_global_python(
    home: &crate::python::PythonHome,
    installed: &InstalledPackage,
    version: HoudiniVersion,
) -> Result<Option<PathBuf>, GlobalError> {
    if installed.manifest.python_dependencies.is_empty() {
        return Ok(None);
    }

    let to_project = |e: crate::python::PythonError| {
        GlobalError::Project(Box::new(crate::project::ProjectError::PythonResolution(
            e.into(),
        )))
    };

    crate::python::initialize(home).await.map_err(to_project)?;

    let collected = crate::python::collect_python_dependencies(
        Some(&version.as_dir_component()),
        std::slice::from_ref(&installed.manifest),
    )
    .map_err(to_project)?;

    if collected.dependencies.is_empty() {
        return Ok(None);
    }

    let resolved = crate::python::resolve_dependencies(home, &collected)
        .await
        .map_err(to_project)?;

    let venv_manager = crate::python::VenvManager::new(home);
    let venv_path = venv_manager
        .ensure_virtual_environment_for(&resolved, &[installed.venv_ref()])
        .await
        .map_err(to_project)?;

    Ok(Some(venv_manager.get_python_site_packages_path(
        &venv_path,
        &resolved.python_version,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use hpm_package::{CompatConfig, HoudiniRange};

    fn manifest_with_compat(range: Option<&str>) -> PackageManifest {
        let mut manifest = PackageManifest::new(
            PackagePath::new("acme/tools").unwrap(),
            "Tools".to_string(),
            "1.0.0".to_string(),
            None,
            Vec::new(),
            None,
        );
        manifest.compat = CompatConfig {
            houdini: range.map(|r| HoudiniRange::parse(r).unwrap()),
            platforms: Vec::new(),
        };
        manifest
    }

    fn hv(s: &str) -> HoudiniVersion {
        HoudiniVersion::parse(s).unwrap()
    }

    #[test]
    fn manifest_file_name_is_prefixed_and_creator_scoped() {
        let a = manifest_file_name(&PackagePath::new("creator-a/tools").unwrap());
        let b = manifest_file_name(&PackagePath::new("creator-b/tools").unwrap());
        assert_eq!(a, "hpm-creator-a.tools.json");
        assert_ne!(a, b, "same slug from different creators must not collide");
        assert!(
            a.starts_with("hpm-"),
            "hpm-owned files must be identifiable"
        );
    }

    #[test]
    fn compatible_package_passes() {
        assert!(check_compatible(&manifest_with_compat(Some("^21")), hv("21.0")).is_ok());
        assert!(check_compatible(&manifest_with_compat(Some(">=20.5, <22")), hv("21.5")).is_ok());
    }

    /// The failure this prevents: an out-of-range package writes a manifest
    /// whose `enable` is false, so Houdini loads nothing and reports nothing.
    #[test]
    fn incompatible_package_is_rejected_up_front() {
        let err = check_compatible(&manifest_with_compat(Some("^21")), hv("22.0")).unwrap_err();
        assert!(
            matches!(err, GlobalError::Incompatible { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn package_without_a_declared_range_is_compatible() {
        assert!(check_compatible(&manifest_with_compat(None), hv("22.0")).is_ok());
    }

    /// A build-level bound must be satisfiable. Evaluating the range against
    /// `major.minor.0` rejected every target the user could name, making the
    /// package impossible to install globally at all.
    #[test]
    fn build_level_compat_bounds_are_satisfiable() {
        let manifest = manifest_with_compat(Some(">=20.5.445, <22"));
        assert!(check_compatible(&manifest, hv("20.5.500")).is_ok());
        assert!(check_compatible(&manifest, hv("20.5")).is_ok());
        assert!(check_compatible(&manifest, hv("20.5.400")).is_err());
        assert!(check_compatible(&manifest, hv("22.0")).is_err());
    }

    /// The ledger is user-editable, and `Path::join` with an absolute or
    /// `..`-bearing component escapes the base directory. `remove` must not
    /// be steerable into deleting a file outside Houdini's packages dir.
    #[test]
    fn only_hpm_owned_bare_filenames_are_deletable() {
        assert_eq!(
            safe_manifest_file_name("hpm-acme.tools.json"),
            Some("hpm-acme.tools.json")
        );

        for hostile in [
            "../../../etc/passwd",
            "../hpm-acme.tools.json",
            "sub/hpm-acme.tools.json",
            "/etc/hpm-evil.json",
            "SideFX_Labs.json",     // not hpm-owned
            "hpm-acme.tools.txt",   // not a manifest
            "hpm-acme.tools.json/", // trailing separator
            "",
            ".",
            "..",
        ] {
            assert_eq!(
                safe_manifest_file_name(hostile),
                None,
                "{hostile:?} must be rejected"
            );
        }
    }

    /// The name hpm writes must itself pass the guard that gates deletion,
    /// or a package could be installed and then never removed.
    #[test]
    fn generated_manifest_names_pass_the_deletion_guard() {
        for name in ["acme/tools", "creator-a/b-c", "x/y0-9"] {
            let file = manifest_file_name(&PackagePath::new(name).unwrap());
            assert_eq!(
                safe_manifest_file_name(&file),
                Some(file.as_str()),
                "hpm wrote {file:?} but would refuse to delete it"
            );
        }
    }
}
