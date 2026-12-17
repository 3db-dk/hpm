//! Record of what `hpm global` installed, per Houdini version or per
//! chosen packages folder.
//!
//! The ledger is the authority for global installs. It exists because the
//! target directory does not belong to hpm: Houdini's user `packages/`
//! directory holds files written by SideFX, by other tools, and by the user
//! by hand. The project-side installer can sweep its output directory and
//! delete anything it doesn't recognise, because it owns that directory
//! outright. Doing the same here would delete other people's files.
//!
//! So every global operation is driven off this file rather than off a
//! directory scan: `list` reads it, `remove` deletes exactly the manifest it
//! names, and `hpm clean` treats its entries as GC roots so the store bytes
//! behind a global install are not collected as unreferenced.
//!
//! Each entry also says why it is there: asked for by name
//! ([`GlobalEntry::explicit`]), or installed because other global installs
//! require it ([`GlobalEntry::required_by`]). `remove` uses that to refuse
//! removing a package another one still needs, and to take away the
//! packages only the removed one needed.
//!
//! There are two kinds of ledger, both in `~/.hpm/global/`:
//!
//! - `houdini-<X.Y>.json`, for Houdini's own user packages folder of one
//!   `major.minor` ([`Ledger::path_for`]).
//! - `houdini-folder-<id>.json`, for a packages folder the user chose (a
//!   studio folder on `HOUDINI_PACKAGE_DIR`, say), keyed by that folder
//!   ([`Ledger::path_for_folder`]) and recording it in [`Ledger::folder`].
//!   The `houdini-` prefix is deliberate: hpm 0.49 and older count every
//!   `houdini-*.json` as a GC root, so an older hpm sharing this `~/.hpm`
//!   still keeps the store copies a folder install uses.

use hpm_package::{IoOp, PackagePath, atomic_write};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use thiserror::Error;

use crate::houdini_prefs::HoudiniVersion;

#[derive(Debug, Error)]
pub enum LedgerError {
    #[error(transparent)]
    Io(#[from] IoOp),

    #[error("Global ledger at {path} is corrupt: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },

    #[error("Failed to serialize the global ledger: {0}")]
    Serialize(#[source] serde_json::Error),
}

/// One globally installed package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalEntry {
    /// Resolved exact version.
    pub version: String,
    /// Registry the package was resolved from, when it was pinned or known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Filename written into the Houdini packages directory. Stored rather
    /// than recomputed so that a naming-scheme change in a later hpm still
    /// removes the file this install actually created.
    pub manifest_file: String,
    /// The store directory this install's manifest points Houdini at.
    /// Informational: `hpm clean` protects the install by its package and
    /// `version`, not by this path.
    pub install_path: PathBuf,
    /// Whether `hpm global add` named this package, rather than installing
    /// it because other global installs require it. A ledger written before
    /// this field existed (hpm 0.46 and older) installed nothing it was not
    /// asked for, so an entry without it reads as asked for.
    #[serde(default = "asked_for")]
    pub explicit: bool,
    /// The global installs for this Houdini version whose installed versions
    /// require this package, by scoped name. Empty when none do.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub required_by: BTreeSet<PackagePath>,
}

/// The default of [`GlobalEntry::explicit`] for an entry that does not say.
fn asked_for() -> bool {
    true
}

/// The packages folder a folder ledger installs into, and the Houdini line
/// its set was chosen for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerFolder {
    /// The folder as the last add named it (absolute).
    pub packages_dir: PathBuf,
    /// The Houdini line the set was chosen for, `major.minor`. A folder holds
    /// one line's set: its packages' Python environments are built for that
    /// line's interpreter.
    pub houdini: String,
}

/// Contents of one ledger: `~/.hpm/global/houdini-<X.Y>.json`, or
/// `~/.hpm/global/houdini-folder-<id>.json` for a chosen folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Ledger {
    /// Set on a folder ledger only: the folder and the Houdini line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<LedgerFolder>,
    /// Keyed by scoped `creator/slug` (stored as that string), so one
    /// package cannot be globally installed twice at different versions for
    /// the same Houdini. A key that is not a package path fails
    /// [`Ledger::load`].
    #[serde(default)]
    pub packages: BTreeMap<PackagePath, GlobalEntry>,
}

impl Ledger {
    /// Path of the ledger for `version` under `hpm_home` (`~/.hpm`).
    pub fn path_for(hpm_home: &Path, version: HoudiniVersion) -> PathBuf {
        hpm_home
            .join("global")
            .join(format!("houdini-{}.json", version.as_dir_component()))
    }

    /// Path of the ledger for a chosen packages folder, from the folder's
    /// identity key (`crate::global::folder_key`): one ledger per folder,
    /// whatever Houdini line it serves.
    pub fn path_for_folder(hpm_home: &Path, folder_key: &str) -> PathBuf {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(folder_key.as_bytes());
        let id: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        hpm_home
            .join("global")
            .join(format!("{FOLDER_LEDGER_PREFIX}{id}.json"))
    }

    /// Whether `file_name` is a folder ledger's.
    pub fn is_folder_ledger_name(file_name: &str) -> bool {
        file_name.starts_with(FOLDER_LEDGER_PREFIX) && file_name.ends_with(".json")
    }

    /// Load the ledger, treating a missing file as empty — nothing has been
    /// installed globally for this Houdini version yet.
    pub fn load(path: &Path) -> Result<Self, LedgerError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(IoOp::wrap("read global ledger", path, e).into()),
        };
        serde_json::from_str(&raw).map_err(|source| LedgerError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn save(&self, path: &Path) -> Result<(), LedgerError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| IoOp::wrap("create global ledger directory", parent, e))?;
        }
        let json = serde_json::to_vec_pretty(self).map_err(LedgerError::Serialize)?;
        atomic_write(path, json)?;
        Ok(())
    }

    /// Record an install, replacing any previous entry for `package`.
    ///
    /// One entry per package per Houdini version: installing a second version
    /// globally replaces the first rather than accumulating, matching the
    /// single manifest file on disk.
    pub fn insert(&mut self, package: &PackagePath, entry: GlobalEntry) -> Option<GlobalEntry> {
        self.packages.insert(package.clone(), entry)
    }

    pub fn remove(&mut self, package: &PackagePath) -> Option<GlobalEntry> {
        self.packages.remove(package)
    }

    /// The entry for `package`, if it is installed.
    pub fn get(&self, package: &PackagePath) -> Option<&GlobalEntry> {
        self.packages.get(package)
    }

    /// Entries as `(package, entry)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (&PackagePath, &GlobalEntry)> {
        self.packages.iter()
    }
}

/// File-name prefix of a folder ledger. It starts with `houdini-` so that an
/// older hpm's collector, which reads every `houdini-*.json`, counts it.
const FOLDER_LEDGER_PREFIX: &str = "houdini-folder-";

/// A ledger entry paired with the package it is filed under.
pub type ScopedEntry = (PackagePath, GlobalEntry);

/// Every global entry across every ledger under `hpm_home`: each Houdini
/// version's and each chosen folder's.
///
/// `hpm clean` uses this: a globally installed package is referenced by no
/// project, so without these roots the mark-and-sweep would classify its CAS
/// directory as unreferenced and delete the bytes out from under a manifest
/// that Houdini still loads.
///
/// Only a missing `global` directory means "no entries". A directory or
/// ledger that cannot be read is an error, never treated as empty: "no roots"
/// and "unreadable roots" must not look the same to a garbage collector.
pub fn all_global_entries(hpm_home: &Path) -> Result<Vec<ScopedEntry>, LedgerError> {
    let dir = hpm_home.join("global");
    let mut entries = Vec::new();

    let read_dir = match std::fs::read_dir(&dir) {
        Ok(rd) => rd,
        // No global directory means nothing was ever installed globally.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
        Err(e) => return Err(IoOp::wrap("read global ledger directory", &dir, e).into()),
    };

    for dir_entry in read_dir {
        let path = dir_entry
            .map_err(|e| IoOp::wrap("read global ledger directory", &dir, e))?
            .path();
        // Only files this module writes are ledgers. Matching every `*.json`
        // would let an unrelated file dropped in this directory (an editor
        // backup, a user's notes) abort cleanup as an unreadable ledger.
        let is_ledger = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("houdini-") && n.ends_with(".json"));
        if !is_ledger {
            continue;
        }
        entries.extend(Ledger::load(&path)?.packages);
    }

    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn entry(version: &str, file: &str) -> GlobalEntry {
        GlobalEntry {
            version: version.to_string(),
            registry: None,
            manifest_file: file.to_string(),
            install_path: PathBuf::from("/store").join(file),
            explicit: true,
            required_by: BTreeSet::new(),
        }
    }

    fn pkg(s: &str) -> PackagePath {
        PackagePath::new(s).unwrap()
    }

    #[test]
    fn ledger_path_is_per_houdini_version() {
        let home = Path::new("/home/u/.hpm");
        let a = Ledger::path_for(home, HoudiniVersion::parse("21.0").unwrap());
        let b = Ledger::path_for(home, HoudiniVersion::parse("22.0").unwrap());
        assert!(a.ends_with("global/houdini-21.0.json"));
        assert!(b.ends_with("global/houdini-22.0.json"));
        assert_ne!(a, b);
    }

    /// A folder ledger is one per folder, and its name starts with
    /// `houdini-` so that hpm 0.49 and older, whose collector reads every
    /// `houdini-*.json`, keep the store copies it uses.
    #[test]
    fn folder_ledgers_are_per_folder_and_seen_by_older_collectors() {
        let home = Path::new("/home/u/.hpm");
        let a = Ledger::path_for_folder(home, "/studio/packages");
        let b = Ledger::path_for_folder(home, "/show/packages");
        assert_ne!(a, b);
        assert_eq!(a, Ledger::path_for_folder(home, "/studio/packages"));
        let name = a.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("houdini-") && name.ends_with(".json"));
        assert!(Ledger::is_folder_ledger_name(name));
        assert!(!Ledger::is_folder_ledger_name("houdini-21.0.json"));
    }

    #[test]
    fn missing_ledger_loads_as_empty() {
        let tmp = TempDir::new().unwrap();
        let ledger = Ledger::load(&tmp.path().join("nope.json")).unwrap();
        assert_eq!(ledger.iter().count(), 0);
    }

    #[test]
    fn round_trips_through_disk() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("global").join("houdini-21.0.json");

        let mut ledger = Ledger::default();
        ledger.insert(&pkg("acme/tools"), entry("1.2.3", "hpm-acme.tools.json"));
        ledger.save(&path).unwrap();

        let loaded = Ledger::load(&path).unwrap();
        let (name, entry) = loaded.iter().next().unwrap();
        assert_eq!(name.as_str(), "acme/tools");
        assert_eq!(entry.version, "1.2.3");
    }

    /// A corrupt ledger must not read as "nothing is installed" — that would
    /// let `hpm clean` collect every globally installed package.
    #[test]
    fn corrupt_ledger_is_an_error_not_an_empty_ledger() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("houdini-21.0.json");
        std::fs::write(&path, b"{ not json").unwrap();

        assert!(matches!(
            Ledger::load(&path),
            Err(LedgerError::Parse { .. })
        ));
    }

    #[test]
    fn all_global_entries_spans_every_houdini_version() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();

        for (version, slug) in [("21.0", "a"), ("22.0", "b")] {
            let mut ledger = Ledger::default();
            ledger.insert(
                &pkg(&format!("acme/{slug}")),
                entry("1.0.0", &format!("hpm-acme.{slug}.json")),
            );
            ledger
                .save(&Ledger::path_for(
                    home,
                    HoudiniVersion::parse(version).unwrap(),
                ))
                .unwrap();
        }

        assert_eq!(all_global_entries(home).unwrap().len(), 2);
    }

    /// An unreadable ledger is reported, not silently dropped — a GC that
    /// cannot read its roots must not conclude there are none.
    #[test]
    fn all_global_entries_reports_unreadable_ledgers() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        std::fs::create_dir_all(home.join("global")).unwrap();
        std::fs::write(home.join("global").join("houdini-21.0.json"), b"broken").unwrap();

        assert!(matches!(
            all_global_entries(home),
            Err(LedgerError::Parse { .. })
        ));
    }

    /// Only files this module writes are ledgers. Treating every `*.json`
    /// as one lets an unrelated file — an editor backup, a user's notes —
    /// abort `hpm clean` as an unreadable ledger.
    #[test]
    fn unrelated_json_files_are_not_treated_as_ledgers() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        std::fs::create_dir_all(home.join("global")).unwrap();
        std::fs::write(home.join("global").join("notes.json"), b"not a ledger").unwrap();

        let mut ledger = Ledger::default();
        ledger.insert(&pkg("acme/tools"), entry("1.0.0", "hpm-acme.tools.json"));
        ledger
            .save(&Ledger::path_for(
                home,
                HoudiniVersion::parse("21.0").unwrap(),
            ))
            .unwrap();

        let entries = all_global_entries(home).expect("stray json must not fail the scan");
        assert_eq!(entries.len(), 1);
    }

    #[test]
    fn entries_carry_their_scoped_package_name() {
        let tmp = TempDir::new().unwrap();
        let home = tmp.path();
        let mut ledger = Ledger::default();
        ledger.insert(&pkg("acme/tools"), entry("1.0.0", "hpm-acme.tools.json"));
        ledger
            .save(&Ledger::path_for(
                home,
                HoudiniVersion::parse("21.0").unwrap(),
            ))
            .unwrap();

        assert_eq!(
            all_global_entries(home).unwrap()[0].0.as_str(),
            "acme/tools"
        );
    }

    #[test]
    fn no_global_dir_yields_no_entries() {
        let tmp = TempDir::new().unwrap();
        assert!(all_global_entries(tmp.path()).unwrap().is_empty());
    }

    /// A global directory that cannot be listed is an error, not "nothing
    /// installed globally": `hpm clean` would otherwise delete global
    /// installs.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_global_dir_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new().unwrap();
        let global = tmp.path().join("global");
        std::fs::create_dir_all(&global).unwrap();
        std::fs::set_permissions(&global, std::fs::Permissions::from_mode(0o000)).unwrap();
        let result = all_global_entries(tmp.path());
        std::fs::set_permissions(&global, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(matches!(result, Err(LedgerError::Io(_))), "{result:?}");
    }

    /// A key that is not a package path fails the load, naming the ledger,
    /// so `hpm global` and `hpm clean` both stop on it rather than skipping it.
    #[test]
    fn a_key_that_is_not_a_package_path_fails_the_load() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("houdini-21.0.json");
        let json = serde_json::json!({ "packages": { "not a path": {
            "version": "1.0.0", "manifest_file": "hpm-x.json", "install_path": "/store/x@1.0.0"
        } } });
        std::fs::write(&path, json.to_string()).unwrap();
        match Ledger::load(&path) {
            Err(LedgerError::Parse { path: p, .. }) => assert_eq!(p, path),
            other => panic!("expected a parse error, got {other:?}"),
        }
    }

    mod format {
        use super::*;
        use proptest::prelude::*;

        fn package() -> impl Strategy<Value = PackagePath> {
            ("[a-c]{1,2}", "[a-c][a-c-]{0,3}[a-c]")
                .prop_map(|(creator, slug)| pkg(&format!("{creator}/{slug}")))
        }

        proptest! {
            /// A ledger round-trips through disk, and its JSON keys are the
            /// scoped `creator/slug` strings ledgers already on disk use.
            #[test]
            fn ledger_round_trips_with_scoped_string_keys(
                installs in prop::collection::vec(
                    (
                        package(),
                        "[0-9]\\.[0-9]\\.[0-9]",
                        any::<bool>(),
                        prop::collection::btree_set(package(), 0..3),
                    ),
                    0..6,
                )
            ) {
                let tmp = TempDir::new().unwrap();
                let path = tmp.path().join("global").join("houdini-21.0.json");
                let mut ledger = Ledger::default();
                for (package, version, explicit, required_by) in &installs {
                    ledger.insert(package, GlobalEntry {
                        explicit: *explicit,
                        required_by: required_by.clone(),
                        ..entry(version, &format!("hpm-{}.json", package.file_stem()))
                    });
                }
                ledger.save(&path).unwrap();

                let loaded = Ledger::load(&path).unwrap();
                prop_assert_eq!(&loaded.packages, &ledger.packages);
                let json: serde_json::Value =
                    serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                let keys: Vec<&str> = json["packages"].as_object().unwrap().keys().map(String::as_str).collect();
                let expected: Vec<String> = ledger.iter().map(|(k, _)| k.to_string()).collect();
                prop_assert_eq!(keys, expected);
            }

            /// A ledger an older hpm wrote, whose entries say nothing about
            /// why they are installed, loads with every entry asked for and
            /// required by nothing: before hpm installed a global package's
            /// requirements, every entry was one the user named. Fields a
            /// newer hpm may add are ignored rather than refused.
            #[test]
            fn an_old_ledger_loads_with_every_entry_asked_for(
                installs in prop::collection::btree_map(
                    package(),
                    ("[0-9]\\.[0-9]\\.[0-9]", prop::option::of("[a-z]{1,6}"), any::<bool>()),
                    0..6,
                )
            ) {
                let tmp = TempDir::new().unwrap();
                let path = tmp.path().join("houdini-21.0.json");
                let packages: serde_json::Map<String, serde_json::Value> = installs
                    .iter()
                    .map(|(package, (version, registry, newer_field))| {
                        let mut e = serde_json::json!({
                            "version": version,
                            "manifest_file": format!("hpm-{}.json", package.file_stem()),
                            "install_path": format!("/store/{}@{version}", package.slug()),
                        });
                        if let Some(registry) = registry {
                            e["registry"] = registry.clone().into();
                        }
                        if *newer_field {
                            e["field_from_a_newer_hpm"] = serde_json::json!({ "x": 1 });
                        }
                        (package.to_string(), e)
                    })
                    .collect();
                std::fs::write(&path, serde_json::json!({ "packages": packages }).to_string()).unwrap();

                let loaded = Ledger::load(&path).unwrap();
                prop_assert_eq!(loaded.packages.len(), installs.len());
                for (package, (version, registry, _)) in &installs {
                    let entry = loaded.get(package).unwrap();
                    prop_assert!(entry.explicit, "{} must read as asked for", package);
                    prop_assert!(entry.required_by.is_empty());
                    prop_assert_eq!(&entry.version, version);
                    prop_assert_eq!(&entry.registry, registry);
                }
            }
        }
    }
}
