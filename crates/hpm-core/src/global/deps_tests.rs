//! `hpm global add` installs what a package requires; `hpm global remove`
//! takes it away again once nothing needs it.
//!
//! The case that reported it: `hpm global add tumbletrove/radial` installed
//! Radial alone, although its version requires `tumbletrove/tumbletrove`
//! (`>=0.68.0`), so Radial's imports failed inside Houdini. A project
//! install had brought the requirement since 0.45.
//!
//! Every test here runs the real add and remove against a registry held in
//! memory, archives already in the download cache, and temporary
//! directories standing in for `~/.hpm` and Houdini's packages directory.

use super::*;
use crate::registry::test_support::{FakeRegistry, entry};
use crate::registry::{RegistryDep, RegistryEntry};
use proptest::prelude::*;
use std::collections::BTreeMap;
use tempfile::TempDir;

const HOUDINI: &str = "21.0";
/// A range that leaves out the Houdini the tests install for.
const NOT_THIS_HOUDINI: &str = "<20";
/// A file someone else put in Houdini's packages directory. No add or
/// remove may touch it.
const FOREIGN: &str = "SideFX_Labs.json";
const FOREIGN_BYTES: &[u8] = b"{\"not\": \"hpm's\"}";

/// One published version.
#[derive(Debug, Clone)]
struct Release {
    name: String,
    version: String,
    deps: Vec<(String, String)>,
    /// The registry says this version does not support the target Houdini.
    registry_incompatible: bool,
    /// Only its `hpm.toml` says so: the registry entry carries no range.
    manifest_incompatible: bool,
    yanked: bool,
}

impl Release {
    fn new(name: &str, version: &str, deps: &[(&str, &str)]) -> Self {
        Self {
            name: name.to_string(),
            version: version.to_string(),
            deps: deps
                .iter()
                .map(|(n, r)| (n.to_string(), r.to_string()))
                .collect(),
            registry_incompatible: false,
            manifest_incompatible: false,
            yanked: false,
        }
    }

    fn entry(&self) -> RegistryEntry {
        RegistryEntry {
            alt: Vec::new(),
            deps: self
                .deps
                .iter()
                .map(|(name, req)| RegistryDep {
                    name: name.clone(),
                    req: req.clone(),
                })
                .collect(),
            houdini_compat: self
                .registry_incompatible
                .then(|| NOT_THIS_HOUDINI.to_string()),
            ..entry(&self.name, &self.version, self.yanked)
        }
    }

    fn toml(&self) -> String {
        let slug = self.name.split('/').nth(1).unwrap();
        let mut toml = format!(
            "[package]\npath = \"{}\"\nname = \"{slug}\"\nversion = \"{}\"\n",
            self.name, self.version
        );
        if self.registry_incompatible || self.manifest_incompatible {
            toml.push_str(&format!("\n[compat]\nhoudini = \"{NOT_THIS_HOUDINI}\"\n"));
        }
        toml.push_str("\n[dependencies]\n");
        for (name, req) in &self.deps {
            toml.push_str(&format!("\"{name}\" = \"{req}\"\n"));
        }
        toml
    }

    /// The archive: the `hpm.toml` and one file, under the slug.
    fn zip(&self) -> Vec<u8> {
        use std::io::Write;
        let slug = self.name.split('/').nth(1).unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(format!("{slug}/hpm.toml"), options).unwrap();
            zip.write_all(self.toml().as_bytes()).unwrap();
            zip.start_file(format!("{slug}/data.txt"), options).unwrap();
            zip.write_all(format!("{} {}", self.name, self.version).as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }
        buf.into_inner()
    }
}

/// A machine with a registry serving `releases`, every archive already
/// downloaded, nothing installed globally yet, and one file in Houdini's
/// packages directory that is not hpm's.
struct World {
    _temp: TempDir,
    hpm_home: PathBuf,
    packages_dir: PathBuf,
    storage: StorageManager,
    fetcher: ArchiveFetcher,
    registries: RegistrySet,
    python: crate::python::PythonHome,
    releases: Vec<Release>,
    runtime: tokio::runtime::Runtime,
    /// `packages_dir` is a chosen folder, with a ledger keyed by it.
    folder: bool,
}

impl World {
    fn new(releases: Vec<Release>) -> Self {
        let temp = TempDir::new().unwrap();
        let home = temp.path().join(".hpm");
        let storage_config = hpm_config::StorageConfig {
            home_dir: home.clone(),
            cache_dir: home.join("cache"),
            packages_dir: home.join("packages"),
            registry_cache_dir: home.join("registry"),
        };
        let storage = StorageManager::new(storage_config.clone()).unwrap();
        let fetcher = ArchiveFetcher::for_storage(&storage_config).unwrap();
        let packages_dir = temp.path().join("houdini21.0").join("packages");
        std::fs::create_dir_all(&packages_dir).unwrap();
        std::fs::write(packages_dir.join(FOREIGN), FOREIGN_BYTES).unwrap();
        let mut world = Self {
            python: crate::python::PythonHome::for_storage(&storage_config),
            hpm_home: home,
            packages_dir,
            storage,
            fetcher,
            registries: RegistrySet::new(),
            releases: Vec::new(),
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
            folder: false,
            _temp: temp,
        };
        world.publish(releases);
        world
    }

    /// Put `releases` in the registry, as a publisher releasing new
    /// versions after some were installed would.
    fn publish(&mut self, releases: Vec<Release>) {
        for r in &releases {
            let key = crate::storage::layout::download_key(&r.name, &r.version).unwrap();
            std::fs::write(self.storage.config.cache_dir.join(key), r.zip()).unwrap();
        }
        self.releases.extend(releases);
        self.registries = RegistrySet::new();
        self.registries.add(Box::new(FakeRegistry::with_entries(
            "studio",
            self.releases.iter().map(Release::entry).collect(),
        )));
    }

    fn target(&self) -> Target<'_> {
        Target {
            hpm_home: &self.hpm_home,
            packages_dir: &self.packages_dir,
            version: hv(),
            folder: self.folder,
        }
    }

    /// The same machine, installing into a chosen studio folder instead of
    /// Houdini's user packages folder.
    fn in_folder(releases: Vec<Release>) -> Self {
        let mut world = Self::new(releases);
        world.packages_dir = world._temp.path().join("studio").join("packages");
        std::fs::create_dir_all(&world.packages_dir).unwrap();
        std::fs::write(world.packages_dir.join(FOREIGN), FOREIGN_BYTES).unwrap();
        world.folder = true;
        world
    }

    fn add(&self, name: &str, req: &str) -> Result<GlobalAdd, GlobalError> {
        self.add_for(&self.target(), name, req)
    }

    fn add_for(
        &self,
        target: &Target<'_>,
        name: &str,
        req: &str,
    ) -> Result<GlobalAdd, GlobalError> {
        let tools = Tools {
            storage: &self.storage,
            fetcher: &self.fetcher,
            registries: &self.registries,
            python: &self.python,
        };
        self.runtime
            .block_on(add_in(target, &tools, name, req, None))
    }

    fn remove(&self, name: &str) -> Result<GlobalRemove, GlobalError> {
        remove_in(&self.target(), &pkg(name))
    }

    fn list(&self) -> Vec<GlobalInstall> {
        list_in(&self.target()).unwrap()
    }

    fn ledger(&self) -> Ledger {
        Ledger::load(&self.target().ledger_path().unwrap()).unwrap()
    }

    /// The ledger's bytes and every file in Houdini's packages directory.
    fn snapshot(&self) -> (Option<Vec<u8>>, BTreeMap<String, Vec<u8>>) {
        let ledger = std::fs::read(self.target().ledger_path().unwrap()).ok();
        let files = std::fs::read_dir(&self.packages_dir)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (
                    e.file_name().to_string_lossy().into_owned(),
                    std::fs::read(e.path()).unwrap(),
                )
            })
            .collect();
        (ledger, files)
    }

    fn installed(&self) -> BTreeMap<String, (String, bool)> {
        self.ledger()
            .iter()
            .map(|(p, e)| (p.to_string(), (e.version.clone(), e.explicit)))
            .collect()
    }

    fn release(&self, name: &str, version: &str) -> &Release {
        self.releases
            .iter()
            .find(|r| r.name == name && r.version == version)
            .unwrap()
    }
}

fn hv() -> HoudiniVersion {
    HoudiniVersion::parse(HOUDINI).unwrap()
}

fn pkg(s: &str) -> PackagePath {
    PackagePath::new(s).unwrap()
}

fn matches(req: &str, version: &str) -> bool {
    crate::registry::solve::requirement(req)
        .unwrap()
        .matches(&semver::Version::parse(version).unwrap())
}

/// What every state the commands leave must satisfy, read back from disk:
/// the ledger, the store copies it points at, and Houdini's packages
/// directory.
fn check_installed_set(world: &World) -> Result<(), TestCaseError> {
    let ledger = world.ledger();
    let mut requires: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for (p, e) in ledger.iter() {
        let manifest = PackageManifest::from_path(&e.install_path.join("hpm.toml"))
            .map_err(|err| TestCaseError::fail(format!("{p}: store copy unreadable: {err}")))?;
        prop_assert_eq!(&manifest.package.version, &e.version, "{} store copy", p);
        prop_assert!(
            check_compatible(&manifest, hv()).is_ok(),
            "{}@{} does not support Houdini {} but is installed",
            p,
            e.version,
            HOUDINI
        );
        prop_assert!(
            world.packages_dir.join(&e.manifest_file).is_file(),
            "{}: its manifest {} is missing",
            p,
            e.manifest_file
        );
        requires.insert(
            p.to_string(),
            closure::registry_requirements(&manifest)
                .into_iter()
                .map(|d| (d.name, d.req))
                .collect(),
        );
    }

    // Every requirement of every installed package is met by what is
    // installed.
    for (p, reqs) in &requires {
        for (dep, req) in reqs {
            let Some(installed) = ledger.get(&pkg(dep)) else {
                return Err(TestCaseError::fail(format!(
                    "{p} requires {dep} {req}, which is not installed"
                )));
            };
            prop_assert!(
                matches(req, &installed.version),
                "{} requires {} {}, but {} is installed",
                p,
                dep,
                req,
                installed.version
            );
        }
    }

    // Every installed package was asked for or is required by one that is
    // installed, and the ledger says which.
    for (p, e) in ledger.iter() {
        let dependents: BTreeSet<PackagePath> = requires
            .iter()
            .filter(|(q, reqs)| **q != p.as_str() && reqs.iter().any(|(d, _)| d == p.as_str()))
            .map(|(q, _)| pkg(q))
            .collect();
        prop_assert!(
            e.explicit || !dependents.is_empty(),
            "{} was not asked for and nothing installed requires it",
            p
        );
        prop_assert_eq!(&e.required_by, &dependents, "{} required_by", p);
    }

    // Houdini's packages directory holds exactly the manifests the ledger
    // records, and the file that was not hpm's, untouched.
    let mut expected: BTreeSet<String> = ledger
        .iter()
        .map(|(_, e)| e.manifest_file.clone())
        .collect();
    expected.insert(FOREIGN.to_string());
    let (_, files) = world.snapshot();
    prop_assert_eq!(files.keys().cloned().collect::<BTreeSet<_>>(), expected);
    prop_assert_eq!(files.get(FOREIGN).map(Vec::as_slice), Some(FOREIGN_BYTES));
    Ok(())
}

// --- The reported case, and the rules one at a time -----------------------

const RADIAL: &str = "acme/radial";
const KIT: &str = "acme/kit";
const FOO: &str = "acme/foo";

/// radial requires kit >=0.68.0; foo requires kit <0.65.0; kit has 0.60.0,
/// 0.68.0 and 0.70.0.
fn radial_world() -> World {
    World::new(vec![
        Release::new(RADIAL, "0.25.1", &[(KIT, ">=0.68.0")]),
        Release::new(FOO, "1.0.0", &[(KIT, "<0.65.0")]),
        Release::new(KIT, "0.60.0", &[]),
        Release::new(KIT, "0.68.0", &[]),
        Release::new(KIT, "0.70.0", &[]),
    ])
}

/// The issue: adding radial installs kit too, at the newest version radial
/// accepts, with a manifest of its own, recorded as radial's dependency.
#[test]
fn adding_a_package_installs_what_it_requires() {
    let world = radial_world();

    let added = world.add(RADIAL, "*").unwrap();

    assert_eq!(added.package.package, RADIAL);
    assert_eq!(
        added
            .dependencies
            .iter()
            .map(|d| (d.install.package.as_str(), d.install.version.as_str()))
            .collect::<Vec<_>>(),
        vec![(KIT, "0.70.0")]
    );
    assert!(world.packages_dir.join("hpm-acme.kit.json").is_file());
    let list = world.list();
    let kit = list.iter().find(|i| i.package == KIT).unwrap();
    assert!(!kit.explicit, "kit was not asked for");
    assert_eq!(kit.required_by, vec![RADIAL.to_string()]);
    assert!(list.iter().find(|i| i.package == RADIAL).unwrap().explicit);
    check_installed_set(&world).unwrap();
}

/// An installed version that does not meet a new requirement moves up to
/// the newest that fits, and stays asked-for if it was.
#[test]
fn an_installed_requirement_too_old_for_the_new_package_is_upgraded() {
    let world = radial_world();
    world.add(KIT, "0.60.0").unwrap();

    let added = world.add(RADIAL, "*").unwrap();

    let kit = &added.dependencies[0];
    assert_eq!(
        (
            kit.install.version.as_str(),
            kit.previous_version.as_deref()
        ),
        ("0.70.0", Some("0.60.0"))
    );
    assert!(kit.install.explicit, "kit was asked for, and still is");
    check_installed_set(&world).unwrap();
}

/// An installed version that already fits is kept, not upgraded.
#[test]
fn an_installed_requirement_that_fits_is_kept() {
    let world = radial_world();
    world.add(KIT, "0.68.0").unwrap();

    let added = world.add(RADIAL, "*").unwrap();

    assert!(added.dependencies.is_empty(), "{:?}", added.dependencies);
    assert_eq!(world.installed()[KIT], ("0.68.0".to_string(), true));
    check_installed_set(&world).unwrap();
}

/// When the upgrade a new package needs would break another installed
/// package, the add fails before writing anything, naming the packages that
/// disagree.
#[test]
fn an_upgrade_that_would_break_another_install_fails_and_writes_nothing() {
    let world = radial_world();
    world.add(FOO, "*").unwrap();
    let before = world.snapshot();

    let err = world.add(RADIAL, "*").unwrap_err();

    let text = err.to_string();
    assert!(matches!(err, GlobalError::Unsatisfiable { .. }), "{text}");
    assert!(text.contains(KIT) && text.contains(FOO), "{text}");
    assert_eq!(world.snapshot(), before);
    assert_eq!(world.installed()[KIT].0, "0.60.0");
}

/// A package of the set that does not support the Houdini version, where
/// only its `hpm.toml` says so, fails the whole add with nothing written.
#[test]
fn a_requirement_that_does_not_support_this_houdini_fails_the_whole_add() {
    let mut kit = Release::new(KIT, "0.70.0", &[]);
    kit.manifest_incompatible = true;
    let world = World::new(vec![
        Release::new(RADIAL, "0.25.1", &[(KIT, ">=0.68.0")]),
        kit,
    ]);
    let before = world.snapshot();

    let err = world.add(RADIAL, "*").unwrap_err();

    assert!(matches!(err, GlobalError::Incompatible { .. }), "{err}");
    assert_eq!(world.snapshot(), before);
}

/// A package another one requires is not removed; removing the one that
/// required it takes it away too.
#[test]
fn remove_refuses_a_required_package_and_takes_dependencies_with_it() {
    let world = radial_world();
    world.add(RADIAL, "*").unwrap();
    let before = world.snapshot();

    let err = world.remove(KIT).unwrap_err();
    match &err {
        GlobalError::StillRequired { dependents, .. } => {
            assert_eq!(dependents, &vec![RADIAL.to_string()]);
        }
        other => panic!("expected StillRequired, got {other:?}"),
    }
    assert!(err.to_string().contains(RADIAL), "{err}");
    assert_eq!(world.snapshot(), before);

    let removed = world.remove(RADIAL).unwrap();

    assert_eq!(
        removed
            .dependencies
            .iter()
            .map(|d| d.package.as_str())
            .collect::<Vec<_>>(),
        vec![KIT]
    );
    assert!(world.ledger().iter().next().is_none());
    check_installed_set(&world).unwrap();
}

/// A package asked for by name stays when the package that also required it
/// is removed.
#[test]
fn a_package_asked_for_stays_when_its_dependent_goes() {
    let world = radial_world();
    world.add(KIT, "*").unwrap();
    world.add(RADIAL, "*").unwrap();

    let removed = world.remove(RADIAL).unwrap();

    assert!(removed.dependencies.is_empty());
    assert_eq!(world.installed()[KIT], ("0.70.0".to_string(), true));
    check_installed_set(&world).unwrap();
}

/// A ledger an older hpm wrote records no requirements. Its entries read as
/// asked for, and the requirements their store copies declare still stop a
/// remove that would break one.
#[test]
fn an_old_ledger_is_read_with_every_entry_asked_for() {
    let world = radial_world();
    world.add(RADIAL, "*").unwrap();
    // Rewrite the ledger as hpm 0.46 wrote it: no `explicit`, no
    // `required_by`.
    let path = world.target().ledger_path().unwrap();
    let mut json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for entry in json["packages"].as_object_mut().unwrap().values_mut() {
        let entry = entry.as_object_mut().unwrap();
        entry.remove("explicit");
        entry.remove("required_by");
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&json).unwrap()).unwrap();

    assert!(world.list().iter().all(|i| i.explicit));
    assert!(matches!(
        world.remove(KIT),
        Err(GlobalError::StillRequired { .. })
    ));
    world.remove(RADIAL).unwrap();
    assert_eq!(
        world.installed().keys().cloned().collect::<Vec<_>>(),
        vec![KIT.to_string()],
        "kit was asked for, as far as an old ledger says"
    );
}

/// Moving the package asked for to a version that no longer needs a
/// dependency removes that dependency.
#[test]
fn a_dependency_nothing_requires_any_more_is_removed() {
    let world = World::new(vec![
        Release::new(RADIAL, "0.25.1", &[(KIT, "*")]),
        Release::new(RADIAL, "0.26.0", &[]),
        Release::new(KIT, "0.70.0", &[]),
    ]);
    world.add(RADIAL, "0.25.1").unwrap();

    let added = world.add(RADIAL, "0.26.0").unwrap();

    assert_eq!(
        added
            .removed
            .iter()
            .map(|r| r.package.as_str())
            .collect::<Vec<_>>(),
        vec![KIT]
    );
    check_installed_set(&world).unwrap();
}

// --- Properties over generated worlds --------------------------------------

const NAMES: [&str; 4] = ["acme/p0", "acme/p1", "acme/p2", "acme/p3"];
const VERSIONS: [&str; 3] = ["1.0.0", "1.1.0", "2.0.0"];
/// Requirements a release may place on another package. `1.1.0` is a bare
/// full version, which means exactly that version. `>=1.1.0` is listed twice
/// so more requirements need a newer version than the oldest.
const REQS: [&str; 8] = [
    "*",
    ">=1.1.0",
    ">=1.1.0",
    ">=2.0.0",
    "<2.0.0",
    "^1",
    "1.1.0",
    ">=1.0.0, <1.1.0",
];

#[derive(Debug, Clone)]
enum Op {
    /// Add the package, unpinned or at one of its versions.
    Add(usize, Option<usize>),
    /// Remove an installed package, picked by this number.
    Remove(usize),
    /// Publish these releases.
    Publish(Vec<Release>),
}

/// A world of 2 to 4 packages, each with 1 to 3 of [`VERSIONS`]. A release
/// requires only packages after it, so the graph has no cycles. Some
/// releases are yanked or declare no support for the target Houdini (in the
/// registry, or, in some worlds, only in their `hpm.toml`).
fn world_strategy() -> impl Strategy<Value = Vec<Release>> {
    let release = (
        prop::bool::weighted(0.75),
        prop::collection::vec(prop::option::weighted(0.7, 0..REQS.len()), NAMES.len()),
        0..16u8,
    );
    (
        2..=NAMES.len(),
        prop::collection::vec(prop::collection::vec(release, VERSIONS.len()), NAMES.len()),
        prop::bool::weighted(0.25),
    )
        .prop_map(|(count, packages, manifest_only)| {
            let mut releases = Vec::new();
            for (i, versions) in packages.into_iter().take(count).enumerate() {
                let any_present = versions.iter().any(|(present, _, _)| *present);
                for (v, (present, deps, roll)) in versions.into_iter().enumerate() {
                    if !present && (any_present || v > 0) {
                        continue;
                    }
                    let deps: Vec<(String, String)> = deps
                        .into_iter()
                        .enumerate()
                        .filter(|(j, _)| *j > i && *j < count)
                        .filter_map(|(j, req)| {
                            req.map(|r| (NAMES[j].to_string(), REQS[r].to_string()))
                        })
                        .collect();
                    releases.push(Release {
                        name: NAMES[i].to_string(),
                        version: VERSIONS[v].to_string(),
                        deps,
                        registry_incompatible: roll == 0,
                        yanked: roll == 1,
                        manifest_incompatible: manifest_only && roll == 2,
                    });
                }
            }
            releases
        })
}

/// A package to add, the ones with the most to require more often.
fn requirer() -> impl Strategy<Value = usize> {
    prop_oneof![3 => Just(0), 2 => Just(1), 1 => Just(2), 1 => Just(3)]
}

/// Some adds at older versions of packages others require (a release
/// requires only packages after it), so later adds meet installed versions
/// too old for them, then any adds and removes.
fn ops_strategy() -> impl Strategy<Value = Vec<Op>> {
    let older = prop::collection::vec((1..NAMES.len(), 0..VERSIONS.len() - 1), 0..3);
    let any_op = prop_oneof![
        3 => (requirer(), prop::option::weighted(0.5, 0..VERSIONS.len()))
            .prop_map(|(p, v)| Op::Add(p, v)),
        1 => (0..8usize).prop_map(Op::Remove),
    ];
    (older, prop::collection::vec(any_op, 1..8)).prop_map(|(mut older, rest)| {
        older.sort_by_key(|a| std::cmp::Reverse(a.0));
        older
            .into_iter()
            .map(|(p, v)| Op::Add(p, Some(v)))
            .chain(rest)
            .collect()
    })
}

/// A release the registry offers to an unpinned choice.
fn usable(r: &Release) -> bool {
    !r.yanked && !r.registry_incompatible
}

/// A release an add of `asked` (at `exact`, when given) may install for it:
/// a version asked for by number is taken even when yanked, but one that
/// does not support this Houdini is refused once fetched.
fn may_ask(r: &Release, exact: Option<&str>) -> bool {
    match exact {
        Some(v) => r.version == v && !r.registry_incompatible,
        None => usable(r),
    }
}

fn semver_of(v: &str) -> semver::Version {
    semver::Version::parse(v).unwrap()
}

/// An independent statement of when an add can succeed: is there a
/// version for each package such that every requirement holds, with the
/// package asked for present at a release `allowed` admits, every other
/// package asked for present, and every installed package (`before`, the
/// package asked for left out) at its version unless it is in `movable`,
/// where it may also take a newer usable one? `movable = ∅` asks whether
/// everything installed can stay as it is.
fn fits(
    world: &World,
    before: &BTreeMap<String, (String, bool)>,
    asked: &str,
    allowed: &dyn Fn(&Release) -> bool,
    movable: &BTreeSet<String>,
) -> bool {
    let names: Vec<&str> = world
        .releases
        .iter()
        .map(|r| r.name.as_str())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let choices: Vec<Vec<Option<&Release>>> = names
        .iter()
        .map(|&n| {
            let mut options: Vec<Option<&Release>> = Vec::new();
            let mandatory = n == asked || before.get(n).is_some_and(|(_, explicit)| *explicit);
            if !mandatory {
                options.push(None);
            }
            for r in world.releases.iter().filter(|r| r.name == n) {
                let ok = if n == asked {
                    allowed(r)
                } else if let Some((installed, _)) = before.get(n) {
                    r.version == *installed
                        || (movable.contains(n)
                            && usable(r)
                            && semver_of(&r.version) > semver_of(installed))
                } else {
                    usable(r)
                };
                if ok {
                    options.push(Some(r));
                }
            }
            options
        })
        .collect();

    fn search<'a>(
        choices: &[Vec<Option<&'a Release>>],
        names: &[&str],
        picked: &mut Vec<Option<&'a Release>>,
    ) -> bool {
        if picked.len() == choices.len() {
            return picked.iter().flatten().all(|r| {
                r.deps.iter().all(|(dep, req)| {
                    let j = names.iter().position(|n| n == dep).unwrap();
                    picked[j].is_some_and(|d| matches(req, &d.version))
                })
            });
        }
        for option in &choices[picked.len()] {
            picked.push(*option);
            if search(choices, names, picked) {
                return true;
            }
            picked.pop();
        }
        false
    }
    search(&choices, &names, &mut Vec::new())
}

/// The installed packages some version of `asked` it may take could come to
/// require, through any version an installed package may move to (its own
/// or a newer one) and any version of a package not installed: what an add
/// may move.
fn could_be_required(
    world: &World,
    before: &BTreeMap<String, (String, bool)>,
    asked: &str,
    exact: Option<&str>,
) -> BTreeSet<String> {
    let may_take = |r: &Release| match before.get(&r.name) {
        Some((installed, _)) if r.name != asked => semver_of(&r.version) >= semver_of(installed),
        _ => true,
    };
    let mut reached = BTreeSet::new();
    let mut queue: Vec<String> = world
        .releases
        .iter()
        .filter(|r| r.name == asked && exact.is_none_or(|v| r.version == v))
        .flat_map(|r| r.deps.iter().map(|(d, _)| d.clone()))
        .collect();
    while let Some(n) = queue.pop() {
        if n == asked || !reached.insert(n.clone()) {
            continue;
        }
        queue.extend(
            world
                .releases
                .iter()
                .filter(|r| r.name == n && may_take(r))
                .flat_map(|r| r.deps.iter().map(|(d, _)| d.clone())),
        );
    }
    reached.retain(|n| n != asked && before.contains_key(n));
    reached
}

fn check_add(
    world: &World,
    asked: &str,
    exact: Option<&str>,
    before: &BTreeMap<String, (String, bool)>,
    snapshot: (Option<Vec<u8>>, BTreeMap<String, Vec<u8>>),
    result: Result<GlobalAdd, GlobalError>,
) -> Result<(), TestCaseError> {
    let after = world.installed();
    let manifest_only = world.releases.iter().any(|r| r.manifest_incompatible);
    let movable = could_be_required(world, before, asked, exact);
    let held: BTreeMap<String, (String, bool)> = before
        .iter()
        .filter(|(n, _)| n.as_str() != asked)
        .map(|(n, v)| (n.clone(), v.clone()))
        .collect();
    match result {
        Err(e) => {
            prop_assert!(
                matches!(
                    e,
                    GlobalError::Unsatisfiable { .. } | GlobalError::Incompatible { .. }
                ),
                "add {} failed for another reason: {}",
                asked,
                e
            );
            prop_assert!(
                snapshot == world.snapshot(),
                "a failed add of {} changed the ledger or the manifests: {}",
                asked,
                e
            );
            if !manifest_only {
                prop_assert!(
                    !fits(world, &held, asked, &|r| may_ask(r, exact), &movable),
                    "add {} failed, but a set fits: {}",
                    asked,
                    e
                );
            }
        }
        Ok(added) => {
            prop_assert_eq!(&added.package.package, asked);
            prop_assert!(after.get(asked).is_some_and(|(_, explicit)| *explicit));
            let chosen = after[asked].0.clone();
            if let Some(v) = exact {
                prop_assert_eq!(&chosen, v);
            }
            // The newest version asked for that some set fits, letting what
            // it could require move up.
            let newest = world
                .releases
                .iter()
                .filter(|r| r.name == asked && may_ask(r, exact))
                .filter(|r| fits(world, &held, asked, &|x| x.version == r.version, &movable))
                .map(|r| semver_of(&r.version))
                .max();
            prop_assert_eq!(
                Some(semver_of(&chosen)),
                newest,
                "add {} chose {}, not the newest version some set fits",
                asked,
                chosen
            );
            let kept_all = fits(
                world,
                &held,
                asked,
                &|x| x.version == chosen,
                &BTreeSet::new(),
            );
            for (name, (version, explicit)) in &held {
                match after.get(name) {
                    None => prop_assert!(
                        !explicit,
                        "add {} removed {}, which was asked for",
                        asked,
                        name
                    ),
                    Some((now, explicit_now)) => {
                        prop_assert_eq!(
                            explicit_now,
                            explicit,
                            "{} changed why it is installed",
                            name
                        );
                        if now != version {
                            prop_assert!(
                                !kept_all,
                                "add {} moved {} from {} to {} although everything could stay",
                                asked,
                                name,
                                version,
                                now
                            );
                            prop_assert!(
                                movable.contains(name),
                                "add {} moved {}, which it cannot come to require",
                                asked,
                                name
                            );
                            prop_assert!(
                                semver::Version::parse(now).unwrap()
                                    > semver::Version::parse(version).unwrap(),
                                "add {} moved {} down from {} to {}",
                                asked,
                                name,
                                version,
                                now
                            );
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_remove(
    world: &World,
    asked: &str,
    before: &BTreeMap<String, (String, bool)>,
    snapshot: (Option<Vec<u8>>, BTreeMap<String, Vec<u8>>),
    result: Result<GlobalRemove, GlobalError>,
) -> Result<(), TestCaseError> {
    let after = world.installed();
    match result {
        Err(GlobalError::NotInstalled { .. }) => {
            prop_assert!(!before.contains_key(asked));
            prop_assert!(snapshot == world.snapshot());
        }
        Err(GlobalError::StillRequired { dependents, .. }) => {
            prop_assert!(
                snapshot == world.snapshot(),
                "a refused remove changed something"
            );
            prop_assert!(!dependents.is_empty());
            for d in &dependents {
                let version = &before[d].0;
                prop_assert!(
                    world
                        .release(d, version)
                        .deps
                        .iter()
                        .any(|(n, _)| n == asked),
                    "{} is named as requiring {}, but does not",
                    d,
                    asked
                );
            }
        }
        Err(e) => return Err(TestCaseError::fail(format!("remove {asked}: {e}"))),
        Ok(_) => {
            prop_assert!(before.contains_key(asked));
            prop_assert!(!after.contains_key(asked));
            for (name, (version, explicit)) in before {
                match after.get(name) {
                    None => prop_assert!(
                        name == asked || !explicit,
                        "remove {} took away {}, which was asked for",
                        asked,
                        name
                    ),
                    Some(now) => prop_assert_eq!(now, &(version.clone(), *explicit)),
                }
            }
        }
    }
    Ok(())
}

/// Run `ops` against `world`, checking each command's own promises and then
/// the state it leaves.
fn run(world: &mut World, ops: Vec<Op>) -> Result<(), TestCaseError> {
    for op in ops {
        let before = world.installed();
        let snapshot = world.snapshot();
        match op {
            Op::Add(p, v) => {
                let asked = NAMES[p];
                if !world.releases.iter().any(|r| r.name == asked) {
                    continue;
                }
                let exact = v.map(|v| VERSIONS[v]).filter(|v| {
                    world
                        .releases
                        .iter()
                        .any(|r| r.name == asked && r.version == *v)
                });
                let result = world.add(asked, exact.unwrap_or("*"));
                check_add(world, asked, exact, &before, snapshot, result)?;
            }
            Op::Remove(k) => {
                // Mostly an installed package; with nothing installed, one
                // that is not.
                let installed: Vec<&String> = before.keys().collect();
                let asked = if installed.is_empty() || k == 0 {
                    NAMES[k % NAMES.len()]
                } else {
                    installed[k % installed.len()].as_str()
                };
                let result = world.remove(asked);
                check_remove(world, asked, &before, snapshot, result)?;
            }
            Op::Publish(releases) => {
                world.publish(releases);
                prop_assert!(
                    snapshot == world.snapshot(),
                    "publishing changed an install"
                );
            }
        }
        check_installed_set(world)?;
    }
    Ok(())
}

/// The reported case and its neighbours, made common: a package `d`
/// (`acme/p1`) is installed at an older version, asked for by name or
/// installed for `w` (`acme/p3`, which takes any `d`), before newer
/// versions of it are published; perhaps `y` (`acme/p2`) is installed with
/// its own requirement on `d`; then `x` (`acme/p0`) is added, whose newest
/// version requires `d` at one of [`REQS`] and whose older one takes any;
/// then some removes. The newer versions of `d` may be yanked or not
/// support the Houdini, and `x`'s newest may require a package (`acme/p3`)
/// besides.
fn upgrade_case() -> impl Strategy<Value = (Vec<Release>, Vec<Op>)> {
    (
        0..VERSIONS.len() - 1,
        prop::collection::vec(0..4u8, VERSIONS.len()),
        0..REQS.len(),
        prop::option::of(0..REQS.len()),
        0..3u8,
        any::<bool>(),
        prop::collection::vec(0..8usize, 0..3),
    )
        .prop_map(
            |(installed, rolls, x_req, y_req, how, x_needs_w, removes)| {
                let (x, d, y, w) = (NAMES[0], NAMES[1], NAMES[2], NAMES[3]);
                let d_release = |i: usize| {
                    let mut r = Release::new(d, VERSIONS[i], &[]);
                    if i > installed {
                        r.yanked = rolls[i] == 0;
                        r.registry_incompatible = rolls[i] == 1;
                    }
                    r
                };
                let early: Vec<Release> = (0..=installed)
                    .map(d_release)
                    .chain([Release::new(w, "1.0.0", &[(d, "*")])])
                    .collect();
                let mut x_newest = vec![(d, REQS[x_req])];
                if x_needs_w {
                    x_newest.push((w, "*"));
                }
                let mut late: Vec<Release> =
                    ((installed + 1)..VERSIONS.len()).map(d_release).collect();
                late.push(Release::new(x, "1.0.0", &[(d, "*")]));
                late.push(Release::new(x, "2.0.0", &x_newest));
                if let Some(r) = y_req {
                    late.push(Release::new(y, "1.0.0", &[(d, REQS[r])]));
                }

                let mut ops = Vec::new();
                // How `d` came to be installed: asked for, for `w`, or both.
                if how != 1 {
                    ops.push(Op::Add(1, Some(installed)));
                }
                if how != 0 {
                    ops.push(Op::Add(3, None));
                }
                ops.push(Op::Publish(late));
                if y_req.is_some() {
                    ops.push(Op::Add(2, None));
                }
                ops.push(Op::Add(0, None));
                ops.extend(removes.into_iter().map(Op::Remove));
                (early, ops)
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever sequence of adds and removes runs against whatever world:
    ///
    /// - after each command, every requirement of every installed package
    ///   is met by the installed version of that package; every installed
    ///   package was asked for or is required by an installed one, and the
    ///   ledger records which; Houdini's packages directory holds exactly
    ///   the recorded manifests and the file that is not hpm's;
    /// - an add that fails (no set fits, or a package of the set does not
    ///   support the Houdini version) changes neither the manifests nor the
    ///   ledger, and fails only when no set fits (where only the registry
    ///   says which versions support the Houdini);
    /// - an add installs the newest version asked for that some set fits,
    ///   and moves no installed package unless that version needs it to,
    ///   only a package the one asked for can come to require, and only up;
    /// - a remove is refused, changing nothing, exactly while an installed
    ///   package still requires the package, naming those; otherwise it
    ///   removes the package and only packages nobody asked for.
    #[test]
    fn prop_global_installs_keep_every_requirement_met(
        releases in world_strategy(),
        ops in ops_strategy(),
    ) {
        run(&mut World::new(releases), ops)?;
    }

    /// The same promises for a chosen packages folder.
    #[test]
    fn prop_a_chosen_folder_keeps_every_requirement_met(
        releases in world_strategy(),
        ops in ops_strategy(),
    ) {
        run(&mut World::in_folder(releases), ops)?;
    }

    /// The same promises where they are hardest to keep: an add whose
    /// newest version needs a newer version of a package installed before
    /// that version was published ([`upgrade_case`]).
    #[test]
    fn prop_an_add_moves_installed_requirements_up_only_as_needed(
        (releases, ops) in upgrade_case(),
    ) {
        run(&mut World::new(releases), ops)?;
    }
}

// --- Chosen packages folders ------------------------------------------------

/// A chosen folder has a ledger of its own: an add there leaves Houdini's
/// user packages folder and its ledger alone, and the folder ledger records
/// the folder and the Houdini line.
#[test]
fn a_chosen_folder_has_its_own_ledger() {
    let world = World::in_folder(radial_world().releases);
    world.add(RADIAL, "*").unwrap();

    assert!(!Ledger::path_for(&world.hpm_home, hv()).exists());
    let path = world.target().ledger_path().unwrap();
    let name = path.file_name().unwrap().to_str().unwrap();
    assert!(Ledger::is_folder_ledger_name(name), "{name}");
    let ledger = world.ledger();
    let folder = ledger.folder.as_ref().unwrap();
    assert_eq!(folder.packages_dir, world.packages_dir);
    assert_eq!(folder.houdini, HOUDINI);
    assert_eq!(
        world.installed().keys().cloned().collect::<Vec<_>>(),
        vec![KIT.to_string(), RADIAL.to_string()]
    );

    let listed = list_folder(&world.hpm_home, &world.packages_dir).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|i| i.manifest_present));
    assert!(
        listed
            .iter()
            .all(|i| i.manifest_path.starts_with(&world.packages_dir))
    );

    let found = folders(&world.hpm_home).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].packages_dir, world.packages_dir);
    assert_eq!(found[0].houdini, hv());
    assert_eq!(
        found[0].manifest_files,
        vec![
            "hpm-acme.kit.json".to_string(),
            "hpm-acme.radial.json".to_string()
        ]
    );

    // `hpm clean` counts it: its store copies are in use.
    let roots: BTreeSet<String> = ledger::all_global_entries(&world.hpm_home)
        .unwrap()
        .into_iter()
        .map(|(p, _)| p.to_string())
        .collect();
    assert_eq!(roots, BTreeSet::from([RADIAL.to_string(), KIT.to_string()]));
}

/// Two folders for one Houdini line are two sets: removing a package from
/// one leaves it installed in the other.
#[test]
fn two_folders_of_one_houdini_line_are_two_sets() {
    let world = World::in_folder(radial_world().releases);
    let other = world._temp.path().join("show").join("packages");
    let other_target = Target {
        packages_dir: &other,
        ..world.target()
    };
    world.add(RADIAL, "*").unwrap();
    world.add_for(&other_target, KIT, "0.68.0").unwrap();

    assert_ne!(
        world.target().ledger_path().unwrap(),
        other_target.ledger_path().unwrap()
    );
    world.remove(RADIAL).unwrap();
    assert!(world.installed().is_empty());
    let left = list_folder(&world.hpm_home, &other).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].package, KIT);
    assert!(other.join("hpm-acme.kit.json").is_file());
    assert_eq!(folders(&world.hpm_home).unwrap().len(), 1);
}

/// Another spelling of the folder finds the same ledger.
#[test]
fn another_spelling_of_the_folder_finds_its_installs() {
    let world = World::in_folder(radial_world().releases);
    world.add(RADIAL, "*").unwrap();
    let spelled = world.packages_dir.join("..").join("packages").join(".");
    assert_eq!(list_folder(&world.hpm_home, &spelled).unwrap().len(), 2);
    remove_from_folder(&world.hpm_home, &spelled, &pkg(RADIAL)).unwrap();
    assert!(world.installed().is_empty());
}

/// A folder holds one Houdini line's set; an add for another line fails
/// with nothing changed, and works once the folder is empty again.
#[test]
fn a_folder_holds_one_houdini_line() {
    let world = World::in_folder(radial_world().releases);
    world.add(KIT, "0.68.0").unwrap();
    let before = world.snapshot();
    let other = Target {
        version: HoudiniVersion::parse("21.5").unwrap(),
        ..world.target()
    };
    assert!(matches!(
        world.add_for(&other, RADIAL, "*"),
        Err(GlobalError::FolderHoldsOtherHoudini { .. })
    ));
    assert_eq!(world.snapshot(), before);

    world.remove(KIT).unwrap();
    assert!(
        !world.target().ledger_path().unwrap().exists(),
        "an emptied folder ledger goes"
    );
    world.add_for(&other, KIT, "0.68.0").unwrap();
    assert_eq!(world.ledger().folder.unwrap().houdini, "21.5");
}

/// Errors about a folder name the folder, not a Houdini version.
#[test]
fn folder_errors_name_the_folder() {
    let world = World::in_folder(radial_world().releases);
    let err = world.remove(KIT).unwrap_err();
    assert!(
        err.to_string()
            .contains(&world.packages_dir.display().to_string()),
        "{err}"
    );
}
