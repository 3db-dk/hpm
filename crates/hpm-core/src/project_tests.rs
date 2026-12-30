use super::houdini_emit::build_houdini_package;
use super::*;
use hpm_package::{ManifestEnvEntry, PackagePath};
use indexmap::IndexMap;
use std::path::Path;
use tempfile::TempDir;

/// Build the `(Config, StorageManager)` pair every `ProjectManager` test
/// needs, rooted inside `temp_dir`. The CAS lives at `<temp>/.hpm/packages`.
/// Shared with the sibling emission-model and Houdini-conformance test
/// modules.
pub(crate) fn test_setup(temp_dir: &Path) -> (Arc<Config>, Arc<StorageManager>) {
    let storage_config = hpm_config::StorageConfig {
        home_dir: temp_dir.join(".hpm"),
        cache_dir: temp_dir.join(".hpm").join("cache"),
        packages_dir: temp_dir.join(".hpm").join("packages"),
        registry_cache_dir: temp_dir.join(".hpm").join("registry"),
    };
    let config = Arc::new(Config {
        storage: storage_config.clone(),
        ..Default::default()
    });
    let storage_manager = Arc::new(StorageManager::new(storage_config).unwrap());
    (config, storage_manager)
}

#[tokio::test]
async fn project_manager_creation() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();

    let _project_manager =
        ProjectManager::new(project_root.clone(), storage_manager, config).unwrap();
    assert!(project_root.join(".hpm").join("packages").exists());
}

#[tokio::test]
async fn new_with_auth_none_matches_new() {
    // Regression: `new(...)` must remain a one-line delegate to
    // `new_with_auth(..., None)`. If the two paths diverge, anonymous
    // callers (the CLI, every existing embedder) would silently drift
    // from the authenticated path's behavior.
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();

    let pm =
        ProjectManager::new_with_auth(project_root.clone(), storage_manager, config, None).unwrap();
    assert!(pm.auth_token.is_none());
    assert!(project_root.join(".hpm").join("packages").exists());
}

#[tokio::test]
async fn new_with_auth_some_stashes_token() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();

    let pm = ProjectManager::new_with_auth(
        project_root,
        storage_manager,
        config,
        Some("supabase-access-token-xyz".to_string()),
    )
    .unwrap();
    assert_eq!(pm.auth_token.as_deref(), Some("supabase-access-token-xyz"));
}

#[test]
fn list_dependencies_empty_project() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();

    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
    let deps = project_manager.list_dependencies().unwrap();
    assert_eq!(deps.len(), 0);
}

#[test]
fn build_houdini_package_basic() {
    let temp_dir = TempDir::new().unwrap();

    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/test-package").unwrap(),
        "Test Package".to_string(),
        "1.0.0".to_string(),
        Some("A test package".to_string()),
        Vec::new(),
        None,
    );

    let package_path = temp_dir.path().join("test-package@1.0.0");
    std::fs::create_dir_all(package_path.join("python")).unwrap();
    std::fs::create_dir_all(package_path.join("otls")).unwrap();

    let installed_package = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path.clone(),
        is_dev: false,
    };

    let houdini_package =
        build_houdini_package(&installed_package, None, &IndexMap::new()).unwrap();
    assert_eq!(
        houdini_package.hpath,
        Some(vec![package_path.to_string_lossy().to_string()])
    );
    assert!(houdini_package.env.is_some());
}

#[test]
fn build_houdini_package_with_project_env_overrides() {
    let temp_dir = TempDir::new().unwrap();

    // Create a manifest with an env var
    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/test-package").unwrap(),
        "Test Package".to_string(),
        "1.0.0".to_string(),
        Some("A test package".to_string()),
        Vec::new(),
        None,
    );
    let mut pkg_env = IndexMap::new();
    pkg_env.insert(
        "MY_CONFIG".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: Some("$HPM_PACKAGE_ROOT/default-config".into()),
            required: false,
        },
    );
    manifest.runtime = pkg_env;

    let package_path = temp_dir.path().join("test-package@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    let installed_package = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path.clone(),
        is_dev: false,
    };

    // Without override: should use package default
    let houdini_package =
        build_houdini_package(&installed_package, None, &IndexMap::new()).unwrap();
    assert_eq!(
        houdini_package.hpath,
        Some(vec![package_path.to_string_lossy().to_string()])
    );
    let env_entries = houdini_package.env.as_ref().unwrap();
    let my_config_entry = env_entries
        .iter()
        .find(|m| m.contains_key("MY_CONFIG"))
        .unwrap();
    match my_config_entry.get("MY_CONFIG").unwrap() {
        // `set` emits a bare flat string: a later flat value overwrites a
        // path-registered variable (OCIO, PYTHONPATH) rather than being
        // appended onto Houdini's flat seed.
        hpm_package::HoudiniEnvValue::Simple(value) => {
            assert!(value.ends_with("/default-config"));
        }
        _ => panic!("Expected Simple env value for `set`"),
    }

    // With a `set` project override: the package's entry is suppressed —
    // the value is carried by the project overrides manifest instead.
    let mut project_overrides = IndexMap::new();
    project_overrides.insert(
        "MY_CONFIG".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: Some("/custom/config/path".into()),
            required: false,
        },
    );

    let houdini_package =
        build_houdini_package(&installed_package, None, &project_overrides).unwrap();
    assert!(
        find_env_entry(&houdini_package, "MY_CONFIG").is_none(),
        "a `set` override must suppress the package's own entry"
    );

    let overrides_pkg = ProjectManager::build_project_overrides_package(&project_overrides)
        .unwrap()
        .expect("a valued override must produce an overrides manifest");
    match find_env_entry(&overrides_pkg, "MY_CONFIG").unwrap() {
        hpm_package::HoudiniEnvValue::Simple(value) => {
            assert_eq!(value, "/custom/config/path");
        }
        _ => panic!("Expected Simple env value for `set`"),
    }
}

#[tokio::test]
async fn build_houdini_package_required_env_without_override_errors() {
    let temp_dir = TempDir::new().unwrap();

    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/needs-config").unwrap(),
        "Needs Config".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let mut pkg_env = IndexMap::new();
    pkg_env.insert(
        "PROJECT_ROOT".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: None,
            required: true,
        },
    );
    manifest.runtime = pkg_env;

    let package_path = temp_dir.path().join("needs-config@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    let installed_package = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path,
        is_dev: false,
    };

    // No project override: required placeholder must trigger MissingRequiredEnv.
    let err = build_houdini_package(&installed_package, None, &IndexMap::new()).unwrap_err();
    match err {
        ProjectError::MissingRequiredEnv { var, package } => {
            assert_eq!(var, "PROJECT_ROOT");
            assert_eq!(package, "needs-config");
        }
        other => panic!("Expected MissingRequiredEnv, got {:?}", other),
    }

    // Project override supplies a value: the package generates cleanly
    // (nothing to emit for the placeholder) and the overrides manifest
    // carries the value.
    let mut overrides = IndexMap::new();
    overrides.insert(
        "PROJECT_ROOT".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: Some("/work/project".into()),
            required: false,
        },
    );
    let pkg = build_houdini_package(&installed_package, None, &overrides).unwrap();
    assert!(
        find_env_entry(&pkg, "PROJECT_ROOT").is_none(),
        "a valueless placeholder has nothing to emit in the package file"
    );
    let overrides_pkg = ProjectManager::build_project_overrides_package(&overrides)
        .unwrap()
        .expect("a valued override must produce an overrides manifest");
    match find_env_entry(&overrides_pkg, "PROJECT_ROOT").unwrap() {
        hpm_package::HoudiniEnvValue::Simple(value) => {
            assert_eq!(value, "/work/project");
        }
        _ => panic!("Expected Simple env value for `set`"),
    }
}

/// Helper: locate a single [runtime]-emitted entry by key.
fn find_env_entry<'a>(
    pkg: &'a hpm_package::HoudiniPackage,
    key: &str,
) -> Option<&'a hpm_package::HoudiniEnvValue> {
    pkg.env.as_ref()?.iter().find_map(|m| m.get(key))
}

/// Build a `[runtime]` entry with conditional variants gated on
/// install_source. The value is only test data: a real dev install is a
/// staged copy with no build tree (see "HDK plugins" in `docs/manifest.md`).
fn dev_only_runtime_entry(value: &str) -> ManifestEnvEntry {
    use hpm_package::{Condition, EnvValue, EnvValueBranch};
    ManifestEnvEntry {
        method: hpm_package::EnvMethod::Prepend,
        value: Some(EnvValue::Conditional(vec![EnvValueBranch {
            when: Condition {
                install_source: Some(hpm_package::InstallSource::Dev),
                ..Default::default()
            },
            set: value.to_string(),
        }])),
        required: false,
    }
}

#[test]
fn runtime_install_source_dev_gates_emission() {
    let temp_dir = TempDir::new().unwrap();

    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/hdk-plugin").unwrap(),
        "HDK Plugin".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let mut runtime = IndexMap::new();
    runtime.insert(
        "HOUDINI_DSO_PATH".to_string(),
        dev_only_runtime_entry("$HPM_PACKAGE_ROOT/build/Release"),
    );
    manifest.runtime = runtime;

    let package_path = temp_dir.path().join("hdk-plugin@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    // is_dev = false: the dev-only variant filters out, the entry has
    // no surviving branches, so HOUDINI_DSO_PATH is not emitted at all.
    let non_dev = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest: manifest.clone(),
        install_path: package_path.clone(),
        is_dev: false,
    };
    let pkg = build_houdini_package(&non_dev, None, &IndexMap::new()).unwrap();
    assert!(
        find_env_entry(&pkg, "HOUDINI_DSO_PATH").is_none(),
        "install_source = 'dev' must not be emitted for non-dev installs"
    );

    // is_dev = true: the dev variant fires, $HPM_PACKAGE_ROOT expands.
    let dev = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path.clone(),
        is_dev: true,
    };
    let pkg = build_houdini_package(&dev, None, &IndexMap::new()).unwrap();
    let entry = find_env_entry(&pkg, "HOUDINI_DSO_PATH")
        .expect("dev-gated variant must be emitted for dev installs");
    // An install-source-only gate is unconditional at runtime (the axis is
    // stripped before compilation), so the value collapses to a plain
    // Detailed list — Houdini's expression grammar has no `true` literal
    // to key a conditional-array element with.
    match entry {
        hpm_package::HoudiniEnvValue::Detailed { method, value } => {
            assert_eq!(method.as_str(), "prepend");
            assert_eq!(
                value,
                &vec![format!("{}/build/Release", package_path.display())]
            );
        }
        other => panic!("expected the collapsed dev value, got {other:?}"),
    }
}

/// Helper: collect every [runtime]-emitted entry for a key, in emission
/// order. `append`/`prepend` overrides combine with the package value, so
/// a key can legitimately appear in more than one env map.
fn collect_env_entries<'a>(
    pkg: &'a hpm_package::HoudiniPackage,
    key: &str,
) -> Vec<&'a hpm_package::HoudiniEnvValue> {
    pkg.env
        .as_ref()
        .map(|env| env.iter().filter_map(|m| m.get(key)).collect())
        .unwrap_or_default()
}

#[test]
fn project_prepend_override_combines_with_dev_variant() {
    let temp_dir = TempDir::new().unwrap();

    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/overridable").unwrap(),
        "Overridable".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let mut runtime = IndexMap::new();
    runtime.insert(
        "HOUDINI_DSO_PATH".to_string(),
        dev_only_runtime_entry("$HPM_PACKAGE_ROOT/build/Release"),
    );
    manifest.runtime = runtime;

    let package_path = temp_dir.path().join("overridable@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    let installed = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path.clone(),
        is_dev: true,
    };

    let mut overrides = IndexMap::new();
    overrides.insert(
        "HOUDINI_DSO_PATH".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Prepend,
            value: Some("/opt/forced/dso".into()),
            required: false,
        },
    );
    let pkg = build_houdini_package(&installed, None, &overrides).unwrap();

    // A `prepend` override combines: the package's own (dev-gated)
    // contribution stays in the package file; the project's prepend is
    // carried once by the overrides manifest, which Houdini processes
    // after every package file.
    let entries = collect_env_entries(&pkg, "HOUDINI_DSO_PATH");
    assert_eq!(
        entries.len(),
        1,
        "the package file must carry only the package's own value"
    );
    match entries[0] {
        hpm_package::HoudiniEnvValue::Detailed { method, value } => {
            assert_eq!(method.as_str(), "prepend");
            assert_eq!(
                value,
                &vec![format!("{}/build/Release", package_path.display())]
            );
        }
        other => panic!("expected the package's dev variant, got {other:?}"),
    }
    let overrides_pkg = ProjectManager::build_project_overrides_package(&overrides)
        .unwrap()
        .expect("a valued override must produce an overrides manifest");
    match find_env_entry(&overrides_pkg, "HOUDINI_DSO_PATH").unwrap() {
        hpm_package::HoudiniEnvValue::Detailed { method, value } => {
            assert_eq!(method.as_str(), "prepend");
            assert_eq!(value, &vec!["/opt/forced/dso".to_string()]);
        }
        other => panic!("expected the project's prepend in the overrides manifest, got {other:?}"),
    }
}

#[test]
fn project_append_override_combines_with_package_value() {
    // The core regression: a project `append`/`prepend` override against a
    // package-provided env var must extend it, emitting both the package's
    // value and the project's, not replace the package's contribution.
    let temp_dir = TempDir::new().unwrap();

    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/lib").unwrap(),
        "Lib".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let mut runtime = IndexMap::new();
    runtime.insert(
        "PYTHONPATH".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Append,
            value: Some("$HPM_PACKAGE_ROOT/python".into()),
            required: false,
        },
    );
    manifest.runtime = runtime;

    let package_path = temp_dir.path().join("lib@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    let installed = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path.clone(),
        is_dev: false,
    };

    let mut overrides = IndexMap::new();
    overrides.insert(
        "PYTHONPATH".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Append,
            value: Some("/work/project/extra".into()),
            required: false,
        },
    );
    let pkg = build_houdini_package(&installed, None, &overrides).unwrap();

    let entries = collect_env_entries(&pkg, "PYTHONPATH");
    assert_eq!(
        entries.len(),
        1,
        "append override must leave the package value in place, not replace it"
    );
    match entries[0] {
        hpm_package::HoudiniEnvValue::Detailed { method, value } => {
            assert_eq!(method.as_str(), "append");
            assert_eq!(value, &vec![format!("{}/python", package_path.display())]);
        }
        other => panic!("expected the package value, got {other:?}"),
    }
    // The project's append is carried once by the overrides manifest.
    let overrides_pkg = ProjectManager::build_project_overrides_package(&overrides)
        .unwrap()
        .expect("a valued override must produce an overrides manifest");
    match find_env_entry(&overrides_pkg, "PYTHONPATH").unwrap() {
        hpm_package::HoudiniEnvValue::Detailed { method, value } => {
            assert_eq!(method.as_str(), "append");
            assert_eq!(value, &vec!["/work/project/extra".to_string()]);
        }
        other => panic!("expected the project's append in the overrides manifest, got {other:?}"),
    }
}

#[test]
fn project_set_override_still_replaces_package_value() {
    // `set` keeps replace semantics: only the project's value is emitted.
    let temp_dir = TempDir::new().unwrap();

    let mut manifest = hpm_package::PackageManifest::new(
        PackagePath::new("studio/lib").unwrap(),
        "Lib".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let mut runtime = IndexMap::new();
    runtime.insert(
        "MY_CONFIG".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: Some("$HPM_PACKAGE_ROOT/default".into()),
            required: false,
        },
    );
    manifest.runtime = runtime;

    let package_path = temp_dir.path().join("lib@1.0.0");
    std::fs::create_dir_all(&package_path).unwrap();

    let installed = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: package_path,
        is_dev: false,
    };

    let mut overrides = IndexMap::new();
    overrides.insert(
        "MY_CONFIG".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Set,
            value: Some("/custom".into()),
            required: false,
        },
    );
    let pkg = build_houdini_package(&installed, None, &overrides).unwrap();

    let entries = collect_env_entries(&pkg, "MY_CONFIG");
    assert_eq!(
        entries.len(),
        0,
        "set override must suppress the package's entry"
    );
    let overrides_pkg = ProjectManager::build_project_overrides_package(&overrides)
        .unwrap()
        .expect("a valued override must produce an overrides manifest");
    match find_env_entry(&overrides_pkg, "MY_CONFIG").unwrap() {
        // `set` emits a bare flat string so the override overwrites a
        // path-registered variable cleanly, load-order-independent.
        hpm_package::HoudiniEnvValue::Simple(value) => {
            assert_eq!(value, "/custom");
        }
        other => panic!("expected Simple env value for `set`, got {other:?}"),
    }
}

#[test]
fn matches_spec_name_handles_scoped_and_bare() {
    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("tumblehead/claudini2").unwrap(),
        "Claudini 2".to_string(),
        "0.4.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let pkg = InstalledPackage {
        version: "0.4.0".to_string(),
        manifest,
        install_path: PathBuf::from("/tmp/claudini2@0.4.0"),
        is_dev: false,
    };

    assert!(ProjectManager::matches_spec_name(
        &pkg,
        "tumblehead/claudini2"
    ));
    assert!(ProjectManager::matches_spec_name(&pkg, "claudini2"));
    assert!(!ProjectManager::matches_spec_name(&pkg, "other/claudini2"));
    assert!(!ProjectManager::matches_spec_name(&pkg, "unrelated"));
}

/// Regression: when a project's hpm.toml lists a scoped dependency name
/// (`creator/slug`), but the installed-packages cache stores the bare slug
/// in `InstalledPackage.name`, the short-circuit must still fire. Otherwise
/// every `sync_dependencies` re-fetches and re-installs every dep, and on
/// Windows the remove-and-recopy can fail with os error 5 when another
/// Houdini holds the package dir open.
#[tokio::test]
async fn install_one_dep_short_circuits_on_scoped_name() {
    let temp_dir = TempDir::new().unwrap();
    let (_config, storage_manager) = test_setup(temp_dir.path());
    let fetcher =
        ArchiveFetcher::new(temp_dir.path().join("cache"), temp_dir.path().join("fetch")).unwrap();

    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("tumblehead/tumblepipe").unwrap(),
        "Tumblepipe".to_string(),
        "1.1.20".to_string(),
        None,
        Vec::new(),
        None,
    );
    let installed = InstalledPackage {
        version: "1.1.20".to_string(),
        manifest,
        install_path: temp_dir.path().join("tumblepipe@1.1.20"),
        is_dev: false,
    };

    // registry_set: None — if the short-circuit misses, install_one_dep
    // would panic on `expect("registry set built when registry deps
    // present")`. Reaching that panic is exactly the bug.
    let spec = hpm_package::DependencySpec::registry("1.1.20", None);
    let outcome = install_one_dep(
        &storage_manager,
        &fetcher,
        None,
        std::slice::from_ref(&installed),
        "tumblehead/tumblepipe",
        &spec,
        None,
    )
    .await
    .expect("scoped lookup must short-circuit on the bare-slug InstalledPackage");

    assert_eq!(outcome.package.slug(), "tumblepipe");
    assert_eq!(outcome.package.version, "1.1.20");
    // Short-circuited Registry: no fresh fetch -> no checksum / source.
    assert!(outcome.checksum.is_none());
    assert!(outcome.source.is_none());
}

/// A registry build offering a solid `alt` archive installs from it, but the
/// outcome the lock is written from still names the zip in `dl`: an hpm that
/// ignores `alt` must be able to install that lock, and the tree checksum is
/// the same for both archives.
#[tokio::test]
async fn install_from_an_alternate_archive_locks_the_zip() {
    use crate::archive_fetcher::alt_tests::{pack_both, serve, tar_zst_alt};
    use crate::registry::test_support::{FakeRegistry, entry};

    let temp_dir = TempDir::new().unwrap();
    let (_config, storage_manager) = test_setup(temp_dir.path());
    let fetcher =
        ArchiveFetcher::new(temp_dir.path().join("cache"), temp_dir.path().join("fetch")).unwrap();
    let builds = pack_both(&temp_dir.path().join("build"));
    let (base, log) = serve(std::collections::HashMap::from([
        ("/tool-1.0.0.zip", (200, builds.zip.clone())),
        ("/tool-1.0.0.tar.zst", (200, builds.zst.clone())),
    ]))
    .await;
    let zip_url = format!("{base}/tool-1.0.0.zip");
    let mut build = entry("acme/tool", "1.0.0", false);
    build.dl = zip_url.clone();
    build.cksum = Some(format!("sha256:{}", builds.zip_sha));
    build.alt = vec![tar_zst_alt(
        format!("{base}/tool-1.0.0.tar.zst"),
        &builds.zst_sha,
    )];
    let mut registries = crate::registry::RegistrySet::new();
    registries.add(Box::new(FakeRegistry::with_entries("studio", vec![build])));

    let spec = hpm_package::DependencySpec::registry("1.0.0", None);
    let outcome = install_one_dep(
        &storage_manager,
        &fetcher,
        Some(&registries),
        &[],
        "acme/tool",
        &spec,
        None,
    )
    .await
    .unwrap();

    assert_eq!(log.lock().unwrap().as_slice(), ["/tool-1.0.0.tar.zst"]);
    assert_eq!(
        outcome.source,
        Some(crate::lock::LockedSource::url(&zip_url, "1.0.0"))
    );
    assert!(outcome.package.install_path.join("otls/a.hda").is_file());

    // The checksum recorded from the solid archive verifies the zip's tree:
    // a lock written here installs from the zip alone.
    let zip_only = temp_dir.path().join("zip-only");
    let (_, zip_storage) = test_setup(&zip_only);
    let zip_fetcher = ArchiveFetcher::new(zip_only.join("cache"), zip_only.join("fetch")).unwrap();
    let source = crate::package_source::PackageSource::url(&zip_url, "1.0.0")
        .unwrap()
        .with_registry_checksum(Some(&builds.zip_sha))
        .unwrap();
    zip_fetcher
        .fetch_into_store::<ProjectError>(
            &zip_storage,
            &source,
            "acme/tool",
            outcome.checksum.as_deref(),
        )
        .await
        .expect("the zip matches the checksum locked from the solid archive");
}

/// Regression: reusing an already-installed tree must repair a program that
/// lost its executable bit in the archive.
///
/// The short-circuit above is exactly why the extraction-time repair never
/// reached an existing install — no re-extraction, so nothing ever looked at
/// the tree again. A user on the affected install saw the package's own
/// `tt_setup` die with `Permission denied (os error 13)` on every launch, and
/// upgrading hpm changed nothing.
#[cfg(unix)]
#[tokio::test]
async fn install_one_dep_repairs_a_lost_executable_bit_on_reuse() {
    use std::os::unix::fs::PermissionsExt;

    let temp_dir = TempDir::new().unwrap();
    let (_config, storage_manager) = test_setup(temp_dir.path());
    let fetcher =
        ArchiveFetcher::new(temp_dir.path().join("cache"), temp_dir.path().join("fetch")).unwrap();

    // A tree as an older hpm extracted it: the Mach-O `tt_setup` the manifest
    // declares as a script, stamped 0644 by the producing zip.
    let install_path = temp_dir.path().join("tumblepipe@1.39.2");
    let tool = install_path.join("bin/macos-aarch64/tt_setup");
    std::fs::create_dir_all(tool.parent().unwrap()).unwrap();
    std::fs::write(&tool, [0xCFu8, 0xFA, 0xED, 0xFE]).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o644)).unwrap();

    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("tumblehead/tumblepipe").unwrap(),
        "Tumblepipe".to_string(),
        "1.39.2".to_string(),
        None,
        Vec::new(),
        None,
    );
    let installed = InstalledPackage {
        version: "1.39.2".to_string(),
        manifest,
        install_path,
        is_dev: false,
    };

    let spec = hpm_package::DependencySpec::registry("1.39.2", None);
    install_one_dep(
        &storage_manager,
        &fetcher,
        None,
        std::slice::from_ref(&installed),
        "tumblehead/tumblepipe",
        &spec,
        None,
    )
    .await
    .expect("already-installed dep short-circuits");

    let mode = std::fs::metadata(&tool).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o755, "the reused tree must come back runnable");
}

/// Regression: a registry-resolved dep that misses the installed-cache
/// short-circuit, with no registries configured, must fail as
/// `NoRegistriesConfigured` (pointing the user at `hpm registry add`) rather
/// than resolving against the empty set and surfacing a misleading
/// `VersionNotFound`.
#[tokio::test]
async fn install_one_dep_no_registries_reports_not_configured() {
    let temp_dir = TempDir::new().unwrap();
    let (_config, storage_manager) = test_setup(temp_dir.path());
    let fetcher =
        ArchiveFetcher::new(temp_dir.path().join("cache"), temp_dir.path().join("fetch")).unwrap();

    // Empty registry set, and no matching installed package, so the
    // resolution branch is reached with nothing to resolve against.
    let registry_set = crate::registry::RegistrySet::new();
    let spec = hpm_package::DependencySpec::registry("1.12.2", None);
    let err = install_one_dep(
        &storage_manager,
        &fetcher,
        Some(&registry_set),
        &[],
        "tumblepipe",
        &spec,
        None,
    )
    .await
    .expect_err("no registries configured must be an error");

    match err {
        ProjectError::NoRegistriesConfigured { name, version_req } => {
            assert_eq!(name, "tumblepipe");
            assert_eq!(version_req, "1.12.2");
        }
        other => panic!("expected NoRegistriesConfigured, got {other:?}"),
    }
}

/// Regression: a Houdini manifest left over from a previous sync (e.g. a
/// dev override that has since been removed) must be swept when its slug
/// no longer appears in the dependency set. Otherwise Houdini keeps
/// loading the stale package on launch.
#[test]
fn sweep_stale_houdini_manifests_removes_orphaned_json() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    // Simulate the prior sync's output: creator.foo.json (current dep) and
    // creator.stale.json (dep that left the set).
    let pkg_dir = &project_manager.project_paths.packages_dir;
    let foo_json = pkg_dir.join("creator.foo.json");
    let stale_json = pkg_dir.join("creator.stale.json");
    let unrelated = pkg_dir.join("README.md");
    std::fs::write(&foo_json, b"{}").unwrap();
    std::fs::write(&stale_json, b"{}").unwrap();
    std::fs::write(&unrelated, b"hello").unwrap();

    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("creator/foo").unwrap(),
        "Foo".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let installed = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: temp_dir.path().join("foo@1.0.0"),
        is_dev: false,
    };

    project_manager
        .sweep_stale_houdini_manifests(std::slice::from_ref(&installed))
        .unwrap();

    assert!(foo_json.exists(), "current dep manifest must be kept");
    assert!(!stale_json.exists(), "stale dep manifest must be swept");
    assert!(unrelated.exists(), "non-json files must be left alone");
}

/// Two creators publishing the same slug must each get their own manifest.
/// Before the filename carried the creator, the second package installed
/// silently overwrote the first, and Houdini loaded only one of them.
#[test]
fn manifests_for_colliding_slugs_do_not_overwrite_each_other() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let make = |creator: &str| {
        let manifest = hpm_package::PackageManifest::new(
            PackagePath::new(format!("{creator}/tools")).unwrap(),
            "Tools".to_string(),
            "1.0.0".to_string(),
            None,
            Vec::new(),
            None,
        );
        InstalledPackage {
            version: "1.0.0".to_string(),
            manifest,
            install_path: temp_dir.path().join(format!("{creator}-tools@1.0.0")),
            is_dev: false,
        }
    };
    let a = make("creator-a");
    let b = make("creator-b");

    for pkg in [&a, &b] {
        project_manager
            .generate_houdini_manifest_with_python(pkg, None, &IndexMap::new())
            .unwrap();
    }

    let pkg_dir = &project_manager.project_paths.packages_dir;
    assert!(pkg_dir.join("creator-a.tools.json").exists());
    assert!(pkg_dir.join("creator-b.tools.json").exists());

    // And both survive a sweep that knows about both.
    project_manager
        .sweep_stale_houdini_manifests(&[a, b])
        .unwrap();
    assert!(pkg_dir.join("creator-a.tools.json").exists());
    assert!(pkg_dir.join("creator-b.tools.json").exists());
}

/// Migration: manifests written by an older hpm used the bare slug. They
/// are not in the current naming scheme, so the sweep clears them and the
/// emitter rewrites them under the creator-scoped name — otherwise Houdini
/// would load the package twice, once per filename.
#[test]
fn sweep_removes_legacy_bare_slug_manifests() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let pkg_dir = &project_manager.project_paths.packages_dir;
    let legacy = pkg_dir.join("foo.json");
    std::fs::write(&legacy, b"{}").unwrap();

    let manifest = hpm_package::PackageManifest::new(
        PackagePath::new("creator/foo").unwrap(),
        "Foo".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    let installed = InstalledPackage {
        version: "1.0.0".to_string(),
        manifest,
        install_path: temp_dir.path().join("foo@1.0.0"),
        is_dev: false,
    };

    project_manager
        .sweep_stale_houdini_manifests(std::slice::from_ref(&installed))
        .unwrap();

    assert!(
        !legacy.exists(),
        "legacy bare-slug manifest must be swept so the package loads once"
    );
}

/// An empty dependency set must still sweep prior manifests.
/// This is the dev-override-removed-and-package-disappeared case: the
/// project resolves zero deps, so nothing iterates the json-write loop,
/// and only the sweep can clear the stale manifest.
#[test]
fn sweep_stale_houdini_manifests_empty_set_clears_all_json() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let pkg_dir = &project_manager.project_paths.packages_dir;
    let dev_only = pkg_dir.join("dev-only.json");
    std::fs::write(&dev_only, b"{}").unwrap();

    project_manager.sweep_stale_houdini_manifests(&[]).unwrap();

    assert!(
        !dev_only.exists(),
        "stale manifest must be swept even when the dep set is empty"
    );
}

/// The project overrides manifest is not a per-package file — the sweep
/// must leave it alone even though its stem is not an installed slug.
#[test]
fn sweep_stale_houdini_manifests_keeps_project_overrides_file() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let overrides_file = project_manager
        .project_paths
        .packages_dir
        .join(PROJECT_OVERRIDES_FILE);
    std::fs::write(&overrides_file, b"{}").unwrap();

    project_manager.sweep_stale_houdini_manifests(&[]).unwrap();

    assert!(
        overrides_file.exists(),
        "the project overrides manifest must survive the sweep"
    );
}

/// `write_project_overrides_manifest` writes the file when the project has
/// `[runtime]` entries and removes it again when they are gone, so a stale
/// override never outlives its hpm.toml entry.
#[test]
fn write_project_overrides_manifest_lifecycle() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let overrides_file = project_manager
        .project_paths
        .packages_dir
        .join(PROJECT_OVERRIDES_FILE);

    let mut overrides = IndexMap::new();
    overrides.insert(
        "TOOL_PATH".to_string(),
        ManifestEnvEntry {
            method: hpm_package::EnvMethod::Append,
            value: Some("/studio/tools".into()),
            required: false,
        },
    );
    project_manager
        .write_project_overrides_manifest(&overrides)
        .unwrap();
    assert!(overrides_file.exists());

    // The emitted JSON must be list-valued with a Houdini-valid method.
    let json: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&overrides_file).unwrap()).unwrap();
    let entry = &json["env"][0]["TOOL_PATH"];
    assert_eq!(entry["method"], "append");
    assert_eq!(entry["value"], serde_json::json!(["/studio/tools"]));

    // Empty table: the file is removed. Removing again is a no-op.
    project_manager
        .write_project_overrides_manifest(&IndexMap::new())
        .unwrap();
    assert!(
        !overrides_file.exists(),
        "an empty [runtime] table must remove the overrides manifest"
    );
    project_manager
        .write_project_overrides_manifest(&IndexMap::new())
        .unwrap();
}

// ---- Property test for install_source filter --------------------------

use proptest::prelude::*;

proptest! {
    /// Safety contract: a `[runtime]` entry whose only variant is gated
    /// `install_source = "dev"` never reaches the Houdini manifest for a
    /// non-dev install. The is_dev=false output must match the output
    /// produced from a manifest where the entry is absent.
    #[test]
    fn prop_install_source_dev_inert_for_registry_install(
        value in prop_oneof![
            Just("$HPM_PACKAGE_ROOT/build/Release".to_string()),
            Just("$HPM_PACKAGE_ROOT/dso".to_string()),
            Just("/abs/static".to_string()),
        ],
        key in prop::sample::select(
            vec!["ALPHA_PATH", "BETA_PATH", "GAMMA_PATH"]
        ),
    ) {
        let temp_dir = TempDir::new().unwrap();

        let mut with_dev = hpm_package::PackageManifest::new(
            PackagePath::new("studio/inertness").unwrap(),
            "Inertness".to_string(),
            "1.0.0".to_string(),
            None,
            Vec::new(),
            None);
        let mut runtime = IndexMap::new();
        runtime.insert(key.to_string(), dev_only_runtime_entry(&value));
        with_dev.runtime = runtime;

        let mut without = with_dev.clone();
        without.runtime = Default::default();

        let pkg_path = temp_dir.path().join("inertness@1.0.0");
        std::fs::create_dir_all(&pkg_path).unwrap();

        let a = build_houdini_package(&InstalledPackage {
            version: "1.0.0".to_string(),
            manifest: with_dev,
            install_path: pkg_path.clone(),
            is_dev: false,
        }, None, &IndexMap::new());
        let b = build_houdini_package(&InstalledPackage {
            version: "1.0.0".to_string(),
            manifest: without,
            install_path: pkg_path,
            is_dev: false,
        }, None, &IndexMap::new());

        // Compare via Debug — HoudiniPackage / HoudiniEnvValue don't
        // implement PartialEq, and a regression that fires the dev
        // branch for is_dev=false would diverge here even when both
        // sides succeed.
        prop_assert_eq!(format!("{:?}", a), format!("{:?}", b));
    }
}

/// Regression: `list_dependencies` reads the manifest directory back, so it
/// has to understand the `<creator>.<slug>.json` naming.
///
/// It previously trimmed `.json` and compared the result against the bare
/// slug, which after the rename can never match — every dependency came back
/// with `installed_package: None` and a dotted name, silently turning
/// every consumer of the listing into a no-op.
#[test]
fn list_dependencies_resolves_creator_scoped_manifests() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();

    // Put a real package in the store so the lookup has something to find.
    let store_dir = config.storage.packages_dir.join("tools@1.0.0");
    std::fs::create_dir_all(&store_dir).unwrap();
    std::fs::write(
        store_dir.join("hpm.toml"),
        "[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();

    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
    let pkg_dir = &project_manager.project_paths.packages_dir;
    std::fs::write(pkg_dir.join("acme.tools.json"), b"{}").unwrap();

    let deps = project_manager.list_dependencies().unwrap();
    assert_eq!(deps.len(), 1, "expected one dependency, got {deps:?}");
    assert_eq!(deps[0].name, "acme/tools", "name must be the scoped path");
    assert!(
        deps[0].installed_package.is_some(),
        "the installed package must be resolved, not reported as missing"
    );
}

/// The installed copy reported for a dependency is the version the project
/// installs, not whichever version the store scan meets first. With
/// TumblePipe 1.40.1 and 1.76.0 both in the store, a project on 1.76.0 was
/// handed 1.40.1, and TumbleTrove Desktop ran that release's (absent)
/// `tt_prepare`, so a launch never migrated the project.
///
/// Exhaustive over which of three installed versions the manifest pins,
/// plus no pin (highest wins), in a store holding all three.
#[test]
fn list_dependencies_reports_the_version_the_project_installs() {
    for pin in [Some("0.9.0"), Some("1.0.0"), Some("1.2.0"), None] {
        let temp_dir = TempDir::new().unwrap();
        let (config, storage_manager) = test_setup(temp_dir.path());
        let project_root = temp_dir.path().join("project");
        std::fs::create_dir_all(&project_root).unwrap();
        for version in ["1.0.0", "0.9.0", "1.2.0"] {
            let dir = config.storage.packages_dir.join(format!("tools@{version}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("hpm.toml"),
                format!(
                    "[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"{version}\"\n"
                ),
            )
            .unwrap();
        }
        if let Some(version) = pin {
            std::fs::write(
                project_root.join("hpm.toml"),
                format!(
                    "[package]\npath = \"acme/project\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
                     [dependencies]\n\"acme/tools\" = \"{version}\"\n"
                ),
            )
            .unwrap();
        }
        let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
        let pkg_dir = &project_manager.project_paths.packages_dir;
        std::fs::write(pkg_dir.join("acme.tools.json"), b"{}").unwrap();

        let deps = project_manager.list_dependencies().unwrap();
        let got = deps[0]
            .installed_package
            .as_ref()
            .map(|p| p.manifest.package.version.clone());
        assert_eq!(got.as_deref(), Some(pin.unwrap_or("1.2.0")), "pin {pin:?}");
    }
}

/// A path dependency's installed copy is its dev install under `_dev/`, the
/// one the emitted Houdini manifest's `hpath` names, never the newest
/// registry copy of the package. A dev launch of TumblePipe 1.89.0 with
/// 1.88.1 in the store was handed 1.88.1, so Desktop ran that release's
/// `tt_prepare` and the project was left a migration short.
///
/// Also: with no readable `hpath`, a path dependency reports no copy rather
/// than a registry one.
#[test]
fn list_dependencies_reports_a_path_dependencys_dev_install() {
    for emitted in [true, false] {
        let temp_dir = TempDir::new().unwrap();
        let (config, storage_manager) = test_setup(temp_dir.path());
        let project_root = temp_dir.path().join("project");
        std::fs::create_dir_all(&project_root).unwrap();
        let manifest = |version: &str| {
            format!("[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"{version}\"\n")
        };
        let registry = config.storage.packages_dir.join("tools@1.88.1");
        std::fs::create_dir_all(&registry).unwrap();
        std::fs::write(registry.join("hpm.toml"), manifest("1.88.1")).unwrap();
        let dev = config
            .storage
            .packages_dir
            .join("_dev")
            .join("tools@1.89.0")
            .join("c528e8cc");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("hpm.toml"), manifest("1.89.0")).unwrap();
        std::fs::write(
            project_root.join("hpm.toml"),
            "[package]\npath = \"acme/project\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\n\"acme/tools\" = { path = \"C:/work/tools\", link = true }\n",
        )
        .unwrap();
        let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
        let pkg_dir = &project_manager.project_paths.packages_dir;
        let body = if emitted {
            serde_json::json!({ "hpath": [dev.to_string_lossy()] }).to_string()
        } else {
            "{}".to_string()
        };
        std::fs::write(pkg_dir.join("acme.tools.json"), body).unwrap();

        let deps = project_manager.list_dependencies().unwrap();
        let got = deps[0].installed_package.as_ref();
        if emitted {
            let got = got.expect("the dev install must be found");
            assert_eq!(got.manifest.package.version, "1.89.0");
            assert_eq!(got.install_path, dev);
            assert!(got.is_dev);
        } else {
            assert!(got.is_none(), "no hpath: got {got:?}, want none");
        }
    }
}

/// A registry dependency follows the emitted `hpath` too, so it is reported
/// as the copy Houdini loads, and an `hpath` outside the store is ignored
/// in favour of the pinned version.
#[test]
fn list_dependencies_follows_the_emitted_hpath() {
    for (target, want) in [("1.0.0", "1.0.0"), ("1.2.0", "1.2.0"), ("outside", "1.2.0")] {
        let temp_dir = TempDir::new().unwrap();
        let (config, storage_manager) = test_setup(temp_dir.path());
        let project_root = temp_dir.path().join("project");
        std::fs::create_dir_all(&project_root).unwrap();
        let manifest = |version: &str| {
            format!("[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"{version}\"\n")
        };
        for version in ["1.0.0", "1.2.0"] {
            let dir = config.storage.packages_dir.join(format!("tools@{version}"));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("hpm.toml"), manifest(version)).unwrap();
        }
        let outside = temp_dir.path().join("elsewhere").join("tools@1.0.0");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("hpm.toml"), manifest("1.0.0")).unwrap();
        std::fs::write(
            project_root.join("hpm.toml"),
            "[package]\npath = \"acme/project\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\n\"acme/tools\" = \"1.2.0\"\n",
        )
        .unwrap();
        let hpath = if target == "outside" {
            outside.clone()
        } else {
            config.storage.packages_dir.join(format!("tools@{target}"))
        };
        let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
        let pkg_dir = &project_manager.project_paths.packages_dir;
        std::fs::write(
            pkg_dir.join("acme.tools.json"),
            serde_json::json!({ "hpath": [hpath.to_string_lossy()] }).to_string(),
        )
        .unwrap();

        let deps = project_manager.list_dependencies().unwrap();
        let got = deps[0]
            .installed_package
            .as_ref()
            .map(|p| p.manifest.package.version.as_str());
        assert_eq!(got, Some(want), "hpath at {target}");
    }
}

/// What a dependency's emitted Houdini manifest says, for the
/// `list_dependencies` property below.
#[derive(Debug, Clone)]
enum Emitted {
    /// `hpath` names the registry copy of this version (installed or not).
    Registry(&'static str),
    /// `hpath` names the dev install (present or not).
    Dev,
    /// `hpath` names a package directory outside the store.
    Outside,
    /// `hpath` names an installed copy of a *different* package.
    Foreign,
    /// A manifest with no `hpath`.
    NoHpath,
    /// Not JSON at all.
    Malformed,
}

/// How the project's `hpm.toml` declares the dependency.
#[derive(Debug, Clone)]
enum Declared {
    NoManifest,
    Pinned(&'static str),
    Path,
}

const VERSIONS: [&str; 4] = ["0.9.0", "1.0.0", "1.2.0", "1.88.1"];

fn emitted_strategy() -> impl Strategy<Value = Emitted> {
    prop_oneof![
        prop::sample::select(VERSIONS.to_vec()).prop_map(Emitted::Registry),
        Just(Emitted::Dev),
        Just(Emitted::Outside),
        Just(Emitted::Foreign),
        Just(Emitted::NoHpath),
        Just(Emitted::Malformed),
    ]
}

fn declared_strategy() -> impl Strategy<Value = Declared> {
    prop_oneof![
        Just(Declared::NoManifest),
        // "2.0.0" is never installed: a pin the store cannot satisfy.
        prop::sample::select(vec!["0.9.0", "1.0.0", "1.2.0", "1.88.1", "2.0.0"])
            .prop_map(Declared::Pinned),
        Just(Declared::Path),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    /// `list_dependencies` reports, for any store (some registry versions,
    /// maybe a dev install) and any way the project declares and emits the
    /// dependency, exactly the copy this oracle names:
    ///
    /// 1. the install the emitted `hpath` names, when it is one of this
    ///    package's installs inside the store, dev installs included;
    /// 2. else nothing for a path dependency (never a registry build);
    /// 3. else the pinned version if installed, nothing if not;
    /// 4. else (no manifest) the highest registry version installed.
    ///
    /// Rule 1 for dev installs and rule 2 are the 2026-11-02 regression: a
    /// dev launch of TumblePipe 1.89.0 was handed the registry 1.88.1.
    #[test]
    fn prop_list_dependencies_reports_the_copy_houdini_loads(
        installed in prop::collection::vec(any::<bool>(), VERSIONS.len()),
        dev_present in any::<bool>(),
        emitted in emitted_strategy(),
        declared in declared_strategy(),
    ) {
        let temp_dir = TempDir::new().unwrap();
        let (config, storage_manager) = test_setup(temp_dir.path());
        let store = config.storage.packages_dir.clone();
        let project_root = temp_dir.path().join("project");
        std::fs::create_dir_all(&project_root).unwrap();
        let manifest = |path: &str, version: &str| {
            format!("[package]\npath = \"{path}\"\nname = \"T\"\nversion = \"{version}\"\n")
        };
        let registry_dir = |v: &str| store.join(format!("tools@{v}"));
        for (v, present) in VERSIONS.iter().zip(&installed) {
            if *present {
                std::fs::create_dir_all(registry_dir(v)).unwrap();
                std::fs::write(registry_dir(v).join("hpm.toml"), manifest("acme/tools", v)).unwrap();
            }
        }
        let dev_dir = store.join("_dev").join("tools@1.89.0").join("c528e8cc");
        if dev_present {
            std::fs::create_dir_all(&dev_dir).unwrap();
            std::fs::write(dev_dir.join("hpm.toml"), manifest("acme/tools", "1.89.0")).unwrap();
        }
        let foreign_dir = store.join("other@1.0.0");
        std::fs::create_dir_all(&foreign_dir).unwrap();
        std::fs::write(foreign_dir.join("hpm.toml"), manifest("acme/other", "1.0.0")).unwrap();
        let outside_dir = temp_dir.path().join("elsewhere").join("tools@1.0.0");
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(outside_dir.join("hpm.toml"), manifest("acme/tools", "1.0.0")).unwrap();

        let dependency = match &declared {
            Declared::NoManifest => None,
            Declared::Pinned(v) => Some(format!("\"{v}\"")),
            Declared::Path => Some("{ path = \"C:/work/tools\", link = true }".to_string()),
        };
        if let Some(dep) = dependency {
            std::fs::write(
                project_root.join("hpm.toml"),
                format!(
                    "[package]\npath = \"acme/project\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
                     [dependencies]\n\"acme/tools\" = {dep}\n"
                ),
            )
            .unwrap();
        }
        let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
        let hpath_body = |dir: &Path| serde_json::json!({ "hpath": [dir.to_string_lossy()] }).to_string();
        let body = match &emitted {
            Emitted::Registry(v) => hpath_body(&registry_dir(v)),
            Emitted::Dev => hpath_body(&dev_dir),
            Emitted::Outside => hpath_body(&outside_dir),
            Emitted::Foreign => hpath_body(&foreign_dir),
            Emitted::NoHpath => "{}".to_string(),
            Emitted::Malformed => "not json".to_string(),
        };
        std::fs::write(project_manager.project_paths.packages_dir.join("acme.tools.json"), body)
            .unwrap();

        // The oracle.
        let is_installed = |v: &str| {
            VERSIONS.iter().zip(&installed).any(|(x, present)| *x == v && *present)
        };
        let from_hpath = match &emitted {
            Emitted::Registry(v) if is_installed(v) => Some((v.to_string(), false)),
            Emitted::Dev if dev_present => Some(("1.89.0".to_string(), true)),
            _ => None,
        };
        let want = from_hpath.or_else(|| match &declared {
            Declared::Path => None,
            Declared::Pinned(v) => is_installed(v).then(|| (v.to_string(), false)),
            Declared::NoManifest => VERSIONS
                .iter()
                .zip(&installed)
                .filter(|(_, present)| **present)
                .map(|(v, _)| semver::Version::parse(v).unwrap())
                .max()
                .map(|v| (v.to_string(), false)),
        });

        let deps = project_manager.list_dependencies().unwrap();
        prop_assert_eq!(deps.len(), 1);
        let got = deps[0]
            .installed_package
            .as_ref()
            .map(|p| (p.manifest.package.version.clone(), p.is_dev));
        prop_assert_eq!(got, want);
    }
}

/// A pinned version that is not in the store resolves to nothing, never to
/// another installed version of the package.
#[test]
fn list_dependencies_never_substitutes_another_version() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let dir = config.storage.packages_dir.join("tools@1.0.0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("hpm.toml"),
        "[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    std::fs::write(
        project_root.join("hpm.toml"),
        "[package]\npath = \"acme/project\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
         [dependencies]\n\"acme/tools\" = \"2.0.0\"\n",
    )
    .unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();
    std::fs::write(
        project_manager
            .project_paths
            .packages_dir
            .join("acme.tools.json"),
        b"{}",
    )
    .unwrap();
    let deps = project_manager.list_dependencies().unwrap();
    assert!(deps[0].installed_package.is_none(), "{deps:?}");
}

/// Files in the manifest directory that are not per-package manifests must
/// not surface as dependencies — they would carry a name matching no
/// installed package.
#[test]
fn list_dependencies_ignores_non_package_manifests() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let project_manager = ProjectManager::new(project_root, storage_manager, config).unwrap();

    let pkg_dir = &project_manager.project_paths.packages_dir;
    std::fs::write(pkg_dir.join(PROJECT_OVERRIDES_FILE), b"{}").unwrap();
    std::fs::write(pkg_dir.join("legacy-bare-slug.json"), b"{}").unwrap();
    std::fs::write(pkg_dir.join("README.md"), b"hi").unwrap();

    let deps = project_manager.list_dependencies().unwrap();
    assert!(deps.is_empty(), "expected no dependencies, got {deps:?}");
}

/// Hash directories in a dev container, sorted.
fn dev_hashes(container: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(container)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.len() == 64)
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// The reclaim after a sync runs detached; wait for the container to hold
/// `want` copies.
async fn wait_for_dev_hashes(container: &Path, want: usize) -> Vec<String> {
    for _ in 0..200 {
        let got = dev_hashes(container);
        if got.len() == want {
            return got;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    dev_hashes(container)
}

/// A dev copy lives exactly as long as a project's manifest points at it.
/// Each sync after a workspace change used to add a full copy that nothing
/// removed (~490 copies, ~500 GB on one machine). Now the sync that moves a
/// project to a new copy reclaims the one it left, and keeps a copy another
/// project still points at.
#[tokio::test(flavor = "multi_thread")]
async fn sync_reclaims_the_dev_copy_it_supersedes_and_no_other() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let workspace = temp_dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("otls")).unwrap();
    std::fs::write(
        workspace.join("hpm.toml"),
        "[package]\npath = \"acme/rig\"\nname = \"Rig\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    std::fs::write(workspace.join("otls/rig.hda"), "v1").unwrap();

    let project = |name: &str| {
        let root = temp_dir.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("hpm.toml"),
            format!(
                "[package]\npath = \"acme/{name}\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
                 [dependencies]\n\"acme/rig\" = {{ path = \"{}\" }}\n",
                workspace.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        ProjectManager::new(root, storage_manager.clone(), config.clone()).unwrap()
    };
    let a = project("a");
    let b = project("b");
    let container = config.storage.packages_dir.join("_dev").join("rig@1.0.0");
    let hpath_of = |pm: &ProjectManager| {
        let json: serde_json::Value = serde_json::from_slice(
            &std::fs::read(pm.project_paths.packages_dir.join("acme.rig.json")).unwrap(),
        )
        .unwrap();
        PathBuf::from(json["hpath"][0].as_str().unwrap())
    };

    a.sync_dependencies().await.unwrap();
    b.sync_dependencies().await.unwrap();
    let first = wait_for_dev_hashes(&container, 1).await;
    assert_eq!(first.len(), 1, "both projects share the one copy");

    // The workspace changes; only A syncs. B still points at the old copy.
    std::fs::write(workspace.join("otls/rig.hda"), "version two").unwrap();
    a.sync_dependencies().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let both = dev_hashes(&container);
    assert_eq!(
        both.len(),
        2,
        "B's copy is kept while B points at it: {both:?}"
    );
    assert!(hpath_of(&b).is_dir());
    assert_ne!(hpath_of(&a), hpath_of(&b));

    // B syncs too: nothing points at the first copy any more.
    b.sync_dependencies().await.unwrap();
    let last = wait_for_dev_hashes(&container, 1).await;
    assert_eq!(last.len(), 1, "the superseded copy is reclaimed: {last:?}");
    assert_eq!(hpath_of(&a), container.join(&last[0]));
    assert_eq!(hpath_of(&b), container.join(&last[0]));
    assert!(container.join(&last[0]).join("otls/rig.hda").is_file());

    // An unchanged sync reuses the copy and reclaims nothing.
    a.sync_dependencies().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(dev_hashes(&container), last);
}

mod dev_copy_props {
    use super::*;
    use std::collections::BTreeSet;

    #[derive(Debug, Clone, Copy)]
    enum Step {
        /// A shipped file changes (a rebuilt DSO, a saved HDA).
        Edit,
        /// Project 0 or 1 syncs (a dev launch, a hython run's pre-sync).
        Sync(usize),
        /// Both projects sync at once (two launches, or a launch during a
        /// sync), each in its own task.
        SyncBoth,
        /// A run against project 0 or 1 starts and holds its copies.
        Hold(usize),
        /// Every run ends.
        Release,
        /// The package's version goes up: its next sync installs into a new
        /// container, leaving the old one to the same-package sweep.
        Bump,
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            2 => Just(Step::Edit),
            4 => (0usize..2).prop_map(Step::Sync),
            2 => Just(Step::SyncBoth),
            1 => (0usize..2).prop_map(Step::Hold),
            1 => Just(Step::Release),
            1 => Just(Step::Bump),
        ]
    }

    fn hpath_of(pm: &ProjectManager) -> Option<PathBuf> {
        let bytes = std::fs::read(pm.project_paths.packages_dir.join("acme.rig.json")).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
        Some(PathBuf::from(json["hpath"][0].as_str()?))
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]

        /// Over any interleaving of workspace edits, syncs of two projects
        /// sharing a dev package, and runs holding a project's copies, with
        /// each sync's reclaim running in the background against the steps
        /// after it:
        ///
        /// - **after every step**, every copy a project points at and every
        ///   copy a run holds exists, complete: no reclaim ever takes a copy
        ///   from under a user;
        /// - **at the end**, a reclaim leaves exactly those copies: disk use
        ///   is bounded by projects and runs, not by launches.
        #[test]
        fn prop_copies_live_exactly_as_long_as_they_are_used(
            steps in prop::collection::vec(step(), 1..12),
        ) {
            let temp_dir = TempDir::new().unwrap();
            let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let (config, storage_manager) = test_setup(temp_dir.path());
                let workspace = temp_dir.path().join("workspace");
                std::fs::create_dir_all(workspace.join("otls")).unwrap();
                let write_version = |minor: usize| {
                    std::fs::write(
                        workspace.join("hpm.toml"),
                        format!(
                            "[package]\npath = \"acme/rig\"\nname = \"Rig\"\nversion = \"1.{minor}.0\"\n"
                        ),
                    )
                    .unwrap();
                };
                let mut minor = 0usize;
                write_version(minor);
                std::fs::write(workspace.join("otls/rig.hda"), "x").unwrap();
                let projects: Vec<ProjectManager> = (0..2)
                    .map(|i| {
                        let root = temp_dir.path().join(format!("p{i}"));
                        std::fs::create_dir_all(&root).unwrap();
                        std::fs::write(
                            root.join("hpm.toml"),
                            format!(
                                "[package]\npath = \"acme/p{i}\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
                                 [dependencies]\n\"acme/rig\" = {{ path = \"{}\" }}\n",
                                workspace.to_string_lossy().replace('\\', "/")
                            ),
                        )
                        .unwrap();
                        ProjectManager::new(root, storage_manager.clone(), config.clone()).unwrap()
                    })
                    .collect();
                let dev_root = config.storage.packages_dir.join("_dev");
                let mut edits = 1usize;
                // What the runs hold, by the model (the copy the project
                // points at when the run starts), kept apart from the holds
                // themselves so a hold that protects nothing cannot also
                // shrink what the property checks.
                let mut held: Vec<PathBuf> = Vec::new();
                let mut holds: Vec<crate::storage::dev_users::DevCopyHold> = Vec::new();

                for step in &steps {
                    match *step {
                        Step::Edit => {
                            edits += 1;
                            // A new size, so the hash moves whatever the
                            // filesystem's mtime resolution.
                            std::fs::write(workspace.join("otls/rig.hda"), "x".repeat(edits)).unwrap();
                        }
                        Step::Sync(i) => {
                            projects[i].sync_dependencies().await.unwrap();
                        }
                        Step::SyncBoth => {
                            let (a, b) = tokio::join!(
                                projects[0].sync_dependencies(),
                                projects[1].sync_dependencies()
                            );
                            a.unwrap();
                            b.unwrap();
                        }
                        Step::Hold(i) => {
                            let packages = &projects[i].project_paths.packages_dir;
                            holds.extend(crate::storage::dev_users::hold_project_dev_copies(packages));
                            held.extend(hpath_of(&projects[i]));
                        }
                        Step::Release => {
                            holds.clear();
                            held.clear();
                        }
                        Step::Bump => {
                            minor += 1;
                            write_version(minor);
                        }
                    }
                    // Checked repeatedly while the syncs' background reclaims
                    // may still run, not once: a copy moved aside and put
                    // back, or removed late, is gone for a moment only.
                    for _ in 0..8 {
                        let in_use: BTreeSet<PathBuf> = projects
                            .iter()
                            .filter_map(hpath_of)
                            .chain(held.iter().cloned())
                            .collect();
                        for copy in &in_use {
                            prop_assert!(
                                copy.join("hpm.toml").is_file() && copy.join("otls/rig.hda").is_file(),
                                "{} is in use but gone after {:?}", copy.display(), step
                            );
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                }

                let in_use: BTreeSet<PathBuf> = projects
                    .iter()
                    .filter_map(hpath_of)
                    .chain(held.iter().cloned())
                    .collect();
                // A final pass over every version's container, as the
                // same-package sweep after a sync would make it.
                let containers: Vec<PathBuf> = std::fs::read_dir(&dev_root)
                    .map(|entries| entries.flatten().map(|e| e.path()).collect())
                    .unwrap_or_default();
                for container in &containers {
                    crate::storage::dev_users::reclaim_dev_copies(
                        container,
                        None,
                        crate::storage::dev_users::Unrecorded::Keep,
                        crate::process_users::process_state,
                    );
                    crate::storage::dev_users::remove_empty_container(container);
                }
                let mut left: BTreeSet<PathBuf> = BTreeSet::new();
                let mut containers_left: BTreeSet<PathBuf> = BTreeSet::new();
                for container in std::fs::read_dir(&dev_root)
                    .map(|entries| entries.flatten().map(|e| e.path()).collect::<Vec<_>>())
                    .unwrap_or_default()
                {
                    containers_left.insert(container.clone());
                    for entry in std::fs::read_dir(&container).unwrap().flatten() {
                        if entry.file_name().len() == 64 {
                            left.insert(entry.path());
                        }
                    }
                }
                let containers_in_use: BTreeSet<PathBuf> =
                    in_use.iter().filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
                prop_assert_eq!(containers_left, containers_in_use);
                prop_assert_eq!(left, in_use);
                Ok(())
            })?;
        }
    }
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]

    /// `project_root()` is the directory the manager was built for, spelled
    /// as it was passed (spaces, dots, `..`, non-ASCII, nesting), so an
    /// embedder need not carry it alongside; the project's files sit in it.
    #[test]
    fn prop_project_root_is_the_directory_the_manager_was_built_for(
        segments in proptest::collection::vec(
            proptest::prop_oneof![
                proptest::strategy::Just("some project".to_string()),
                proptest::strategy::Just("v1.2".to_string()),
                proptest::strategy::Just(".".to_string()),
                proptest::strategy::Just("..".to_string()),
                proptest::strategy::Just("prøjekt".to_string()),
                "[a-z]{1,6}",
            ],
            1..4,
        ),
    ) {
        let temp_dir = TempDir::new().unwrap();
        let (config, storage_manager) = test_setup(temp_dir.path());
        let base = temp_dir.path().join("base").join("deeper");
        std::fs::create_dir_all(&base).unwrap();
        // One step at a time: `create_dir_all` of a path ending in `.`
        // does not create the directory before it.
        let root = segments.iter().fold(base, |p, s| {
            let next = p.join(s);
            std::fs::create_dir_all(&next).unwrap();
            next
        });
        let manager = ProjectManager::new(root.clone(), storage_manager, config).unwrap();
        proptest::prop_assert_eq!(manager.project_root(), root.as_path());
        proptest::prop_assert_eq!(&manager.project_paths.manifest_file, &root.join("hpm.toml"));
        proptest::prop_assert!(root.join(".hpm").join("packages").is_dir());
    }
}

/// When a project moves to a new version of a dev package, the old version's
/// container is reclaimed by the same-package sweep, but only once no project
/// points at it: unlike an age or version-order rule, another project still
/// on the old version keeps its copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_version_reclaims_the_old_container_once_nothing_points_at_it() {
    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let workspace = temp_dir.path().join("workspace");
    std::fs::create_dir_all(workspace.join("otls")).unwrap();
    let version = |v: &str| {
        std::fs::write(
            workspace.join("hpm.toml"),
            format!("[package]\npath = \"acme/rig\"\nname = \"Rig\"\nversion = \"{v}\"\n"),
        )
        .unwrap();
    };
    version("1.0.0");
    std::fs::write(workspace.join("otls/rig.hda"), "v1").unwrap();
    let project = |name: &str| {
        let root = temp_dir.path().join(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("hpm.toml"),
            format!(
                "[package]\npath = \"acme/{name}\"\nname = \"P\"\nversion = \"0.1.0\"\n\n\
                 [dependencies]\n\"acme/rig\" = {{ path = \"{}\" }}\n",
                workspace.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        ProjectManager::new(root, storage_manager.clone(), config.clone()).unwrap()
    };
    let a = project("a");
    let b = project("b");
    a.sync_dependencies().await.unwrap();
    b.sync_dependencies().await.unwrap();
    let old = config.storage.packages_dir.join("_dev").join("rig@1.0.0");
    assert_eq!(wait_for_dev_hashes(&old, 1).await.len(), 1);

    version("1.1.0");
    a.sync_dependencies().await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(
        dev_hashes(&old).len(),
        1,
        "B still points at 1.0.0; the container holds {:?}",
        walkdir::WalkDir::new(&old)
            .into_iter()
            .flatten()
            .map(|e| e.path().strip_prefix(&old).unwrap().display().to_string())
            .collect::<Vec<_>>()
    );

    b.sync_dependencies().await.unwrap();
    for _ in 0..200 {
        if !old.exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    assert!(!old.exists(), "1.0.0 is gone once nothing points at it");
    let new = config.storage.packages_dir.join("_dev").join("rig@1.1.0");
    assert_eq!(dev_hashes(&new).len(), 1);
}

mod lock_building {
    use super::*;
    use crate::lock::{LockFile, LockedDependency, LockedSource};

    fn outcome(
        name: &str,
        version: &str,
        checksum: Option<&str>,
        source: Option<LockedSource>,
    ) -> (String, InstallOutcome) {
        let manifest = hpm_package::parse_manifest_str(&format!(
            "[package]\npath = \"{name}\"\nname = \"x\"\nversion = \"{version}\"\n"
        ))
        .unwrap();
        (
            name.to_string(),
            InstallOutcome {
                package: InstalledPackage {
                    version: version.to_string(),
                    manifest,
                    install_path: PathBuf::from("/store").join(version),
                    is_dev: false,
                },
                checksum: checksum.map(str::to_string),
                source,
                skipped_links: Vec::new(),
            },
        )
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

        /// `--frozen-lockfile`'s check: a lock built from a sync is current
        /// for that sync, through a save and load too, and stops being
        /// current when any dependency version, the dependency set, a
        /// Python requirement or the project's version changes.
        #[test]
        fn a_lock_is_current_exactly_for_the_sync_it_records(
            deps in proptest::collection::btree_map("acme/[a-z]{1,6}", (0u8..5, 0u8..5), 1..6),
            python in proptest::collection::btree_map("[a-z]{1,6}", "(>=|==)1\\.[0-9]", 0..4),
            which in proptest::prelude::any::<proptest::sample::Index>(),
        ) {
            let temp = TempDir::new().unwrap();
            let manifest_text = |version: &str, python: &std::collections::BTreeMap<String, String>| {
                let mut text = format!(
                    "[package]\npath = \"studio/proj\"\nname = \"proj\"\nversion = \"{version}\"\n\n[python_dependencies]\n"
                );
                for (name, req) in python {
                    text += &format!("{name} = \"{req}\"\n");
                }
                text
            };
            let manifest = hpm_package::parse_manifest_str(&manifest_text("0.1.0", &python)).unwrap();
            let outcomes: Vec<_> = deps
                .iter()
                .map(|(name, (major, minor))| {
                    let version = format!("{major}.{minor}.0");
                    let source = LockedSource::url(format!("https://r/{name}.zip"), version.clone());
                    outcome(name, &version, Some("aa"), Some(source))
                })
                .collect();
            let rt = tokio::runtime::Runtime::new().unwrap();
            let lock = rt.block_on(manager(&temp).lock_file(&manifest, &outcomes, None)).unwrap();
            proptest::prop_assert!(ProjectManager::lock_is_current(&manifest, &outcomes, &lock));
            let saved = temp.path().join("hpm.lock");
            lock.save(&saved).unwrap();
            let loaded = LockFile::load(&saved).unwrap();
            proptest::prop_assert!(ProjectManager::lock_is_current(&manifest, &outcomes, &loaded));

            let i = which.index(outcomes.len());
            let mut bumped = outcomes.clone();
            bumped[i].1.package.version = "9.9.9".to_string();
            proptest::prop_assert!(!ProjectManager::lock_is_current(&manifest, &bumped, &lock));
            let mut fewer = outcomes.clone();
            fewer.remove(i);
            proptest::prop_assert!(!ProjectManager::lock_is_current(&manifest, &fewer, &lock));
            let mut more_python = python.clone();
            more_python.insert("new0".to_string(), ">=1.0".to_string());
            let more = hpm_package::parse_manifest_str(&manifest_text("0.1.0", &more_python)).unwrap();
            proptest::prop_assert!(!ProjectManager::lock_is_current(&more, &outcomes, &lock));
            if let Some(dropped) = python.keys().next() {
                let mut fewer_python = python.clone();
                fewer_python.remove(dropped);
                let fewer = hpm_package::parse_manifest_str(&manifest_text("0.1.0", &fewer_python)).unwrap();
                proptest::prop_assert!(!ProjectManager::lock_is_current(&fewer, &outcomes, &lock));
            }
            let other_version = hpm_package::parse_manifest_str(&manifest_text("0.2.0", &python)).unwrap();
            proptest::prop_assert!(!ProjectManager::lock_is_current(&other_version, &outcomes, &lock));
        }
    }

    fn project() -> hpm_package::PackageManifest {
        hpm_package::parse_manifest_str(
            "[package]\npath = \"studio/proj\"\nname = \"proj\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\n\"acme/cached\" = \"2.0.0\"\n\n\
             [python_dependencies]\nnumpy = \">=1.24\"\nrequests = { extras = [\"socks\"] }\n",
        )
        .unwrap()
    }

    fn manager(temp: &TempDir) -> ProjectManager {
        let (config, storage) = test_setup(temp.path());
        let root = temp.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        ProjectManager::new(root, storage, config).unwrap()
    }

    fn prior_with(source: LockedSource) -> LockFile {
        let mut prior = LockFile::new("proj".into(), "0.1.0".into());
        prior.add_dependency(
            "acme/cached".into(),
            LockedDependency {
                version: "2.0.0".into(),
                checksum: Some("bb".into()),
                source,
            },
        );
        prior
    }

    /// A fresh fetch records what it fetched; an install found in the store
    /// keeps the previous lock entry's checksum and source; a path
    /// dependency records its path; Python dependencies record their
    /// requirement (`*` when none).
    #[tokio::test]
    async fn the_lock_records_each_install_and_keeps_what_a_store_hit_cannot_know() {
        let temp = TempDir::new().unwrap();
        let fetched = LockedSource::url("https://r/tools-1.0.0.zip", "1.0.0");
        let path = LockedSource::path("../rig");
        let outcomes = vec![
            outcome("acme/tools", "1.0.0", Some("aa"), Some(fetched.clone())),
            outcome("acme/cached", "2.0.0", None, None),
            outcome("acme/rig", "0.1.0", None, Some(path.clone())),
        ];
        let prior_source = LockedSource::url("https://r/cached-2.0.0.zip", "2.0.0");
        let lock = manager(&temp)
            .lock_file(
                &project(),
                &outcomes,
                Some(&prior_with(prior_source.clone())),
            )
            .await
            .unwrap();
        let dep = |n: &str| lock.get_dependency(n).unwrap().clone();
        assert_eq!(dep("acme/tools").source, fetched);
        assert_eq!(dep("acme/tools").checksum.as_deref(), Some("aa"));
        assert_eq!(dep("acme/cached").source, prior_source);
        assert_eq!(dep("acme/cached").checksum.as_deref(), Some("bb"));
        assert_eq!(dep("acme/rig").source, path);
        assert_eq!(lock.python_dependencies["numpy"].version, ">=1.24");
        assert_eq!(lock.python_dependencies["requests"].version, "*");
        assert_eq!(lock.package.name, "proj");
    }

    /// A store hit with no usable previous entry (none, or an older hpm's
    /// `"unresolved"` placeholder) has its source looked up in the
    /// project's registries; it is never written as a URL nobody can fetch.
    /// With no registry to ask, building the lock fails and says why.
    #[tokio::test]
    async fn a_store_hit_without_a_known_source_is_resolved_never_invented() {
        let temp = TempDir::new().unwrap();
        let manager = manager(&temp);
        let outcomes = vec![outcome("acme/cached", "2.0.0", None, None)];
        let placeholder = prior_with(LockedSource::url("unresolved", "2.0.0"));
        for prior in [None, Some(&placeholder)] {
            match manager.lock_file(&project(), &outcomes, prior).await {
                Err(ProjectError::RegistryResolution {
                    name, version_req, ..
                }) => {
                    assert_eq!(
                        (name.as_str(), version_req.as_str()),
                        ("acme/cached", "2.0.0")
                    );
                }
                other => panic!("expected a resolution error, got {other:?}"),
            }
        }
    }
}

mod package_env_not_ready {
    use super::*;

    fn manager_at(temp: &TempDir, manifest: Option<&str>) -> ProjectManager {
        let (config, storage) = test_setup(temp.path());
        let root = temp.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        if let Some(m) = manifest {
            std::fs::write(root.join("hpm.toml"), m).unwrap();
        }
        ProjectManager::new(root, storage, config).unwrap()
    }

    const WITH_DEP: &str = "[package]\npath = \"studio/proj\"\nname = \"proj\"\nversion = \"0.1.0\"\n\n[dependencies]\n\"acme/tools\" = \"1.0.0\"\n";

    async fn message(manager: &ProjectManager) -> String {
        match manager.resolve_package_env(&[]).await {
            Err(
                e @ (ProjectError::PackageEnvNoManifest { .. }
                | ProjectError::PackageEnvNoLock { .. }
                | ProjectError::PackageEnvNotInstalled { .. }),
            ) => e.to_string(),
            other => panic!("expected a not-ready error, got {other:?}"),
        }
    }

    /// Each way a package environment is not ready yet is reported before
    /// anything is resolved, with a message that says what to do. The text
    /// is shown to users (by TumbleTrove Desktop too).
    #[tokio::test]
    async fn each_not_ready_case_says_what_to_do() {
        let temp = TempDir::new().unwrap();
        let no_manifest = message(&manager_at(&temp, None)).await;
        assert!(
            no_manifest.starts_with("No hpm.toml found at "),
            "{no_manifest}"
        );
        assert!(
            no_manifest.ends_with(" — a package environment needs a project manifest."),
            "{no_manifest}"
        );

        let temp = TempDir::new().unwrap();
        let no_lock = message(&manager_at(&temp, Some(WITH_DEP))).await;
        assert!(no_lock.starts_with("Could not read "), "{no_lock}");
        assert!(
            no_lock.ends_with(
                "Run 'hpm install' to resolve and lock this project's dependencies before running a package-env script."
            ),
            "{no_lock}"
        );

        let temp = TempDir::new().unwrap();
        let manager = manager_at(&temp, Some(WITH_DEP));
        let mut lock = crate::lock::LockFile::new("proj".into(), "0.1.0".into());
        lock.add_dependency(
            "acme/tools".into(),
            crate::lock::LockedDependency {
                version: "1.0.0".into(),
                checksum: None,
                source: crate::lock::LockedSource::url("https://r/t.zip", "1.0.0"),
            },
        );
        lock.save(&temp.path().join("project").join("hpm.lock"))
            .unwrap();
        assert_eq!(
            message(&manager).await,
            "Dependency acme/tools@1.0.0 is locked but not installed. Run 'hpm install' to populate the package environment."
        );
    }

    /// With nothing declaring Python dependencies, the environment is the
    /// project's own `python/` first, then each locked dependency's, and no
    /// venv (uv is not even fetched).
    #[tokio::test]
    async fn the_package_env_puts_the_project_python_first_and_builds_no_empty_venv() {
        let temp = TempDir::new().unwrap();
        let manager = manager_at(&temp, Some(WITH_DEP));
        let project = temp.path().join("project");
        std::fs::create_dir_all(project.join("python")).unwrap();
        let source = temp.path().join("tools-src");
        std::fs::create_dir_all(source.join("python")).unwrap();
        std::fs::write(
            source.join("hpm.toml"),
            "[package]\npath = \"acme/tools\"\nname = \"t\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        let installed = manager
            .storage_manager
            .install_into_cas(&source, "acme/tools", "1.0.0")
            .await
            .unwrap();
        let mut lock = crate::lock::LockFile::new("proj".into(), "0.1.0".into());
        lock.add_dependency(
            "acme/tools".into(),
            crate::lock::LockedDependency {
                version: "1.0.0".into(),
                checksum: None,
                source: crate::lock::LockedSource::url("https://r/t.zip", "1.0.0"),
            },
        );
        lock.save(&project.join("hpm.lock")).unwrap();

        let env = manager.resolve_package_env(&[]).await.unwrap();
        assert_eq!(
            env.python_paths,
            vec![
                project.join("python"),
                installed.install_path.join("python")
            ]
        );
        assert_eq!((env.venv_bin, env.virtual_env), (None, None));
    }
}

/// `[install] parallel_downloads` bounds how many installs a sync runs at
/// once: four URL dependencies, served slowly by a local server that records
/// how many requests overlap, never overlap with a limit of 1, and do with 4.
#[tokio::test(flavor = "multi_thread")]
async fn parallel_downloads_bounds_concurrent_installs() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let temp_dir = TempDir::new().unwrap();
    let srv = temp_dir.path().join("srv");
    for i in 0..4 {
        let pkg = temp_dir.path().join(format!("src{i}"));
        std::fs::create_dir_all(pkg.join("otls")).unwrap();
        std::fs::write(pkg.join("otls/a.hda"), format!("pkg {i}")).unwrap();
        std::fs::write(
            pkg.join("hpm.toml"),
            format!("[package]\npath = \"acme/p{i}\"\nname = \"p{i}\"\nversion = \"1.0.0\"\n"),
        )
        .unwrap();
        crate::packer::pack(
            &pkg,
            &format!("p{i}"),
            "1.0.0",
            &srv,
            None,
            None,
            &hpm_package::StageConfig::default(),
            crate::packer::ArchiveLayout::default(),
        )
        .unwrap();
    }

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let active = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    {
        let (active, peak, srv) = (active.clone(), peak.clone(), srv.clone());
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let (active, peak, srv) = (active.clone(), peak.clone(), srv.clone());
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let file = request
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .trim_start_matches('/')
                        .to_string();
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                    let body = std::fs::read(srv.join(&file)).unwrap_or_default();
                    active.fetch_sub(1, Ordering::SeqCst);
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(&body).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
    }

    let deps: String = (0..4)
        .map(|i| {
            format!("\"acme/p{i}\" = {{ url = \"{base}/p{i}-1.0.0.zip\", version = \"1.0.0\" }}\n")
        })
        .collect();
    for (limit, home) in [(1usize, "one"), (4, "four")] {
        let root = temp_dir.path().join(format!("project-{home}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("hpm.toml"),
            format!("[package]\npath = \"acme/app\"\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}"),
        )
        .unwrap();
        let (base_config, storage) = test_setup(&temp_dir.path().join(home));
        let config = Arc::new(Config {
            install: hpm_config::InstallConfig {
                parallel_downloads: std::num::NonZeroUsize::new(limit).unwrap(),
            },
            ..(*base_config).clone()
        });
        peak.store(0, Ordering::SeqCst);
        let outcomes = ProjectManager::new(root, storage, config)
            .unwrap()
            .sync_dependencies()
            .await
            .unwrap();
        assert_eq!(outcomes.len(), 4);
        let seen = peak.load(Ordering::SeqCst);
        if limit == 1 {
            assert_eq!(seen, 1, "limit 1 let {seen} downloads overlap");
        } else {
            assert!(seen > 1, "limit 4 never overlapped downloads");
        }
    }
}

/// A manager built with a download-progress callback reports each package a
/// sync downloads, by the name the project depends on it under, ending on a
/// report of every byte; a second sync, with everything installed, reports
/// nothing.
#[tokio::test]
async fn sync_reports_download_progress() {
    use crate::archive_fetcher::DownloadProgress;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let temp_dir = TempDir::new().unwrap();
    let pkg = temp_dir.path().join("src");
    std::fs::create_dir_all(pkg.join("otls")).unwrap();
    std::fs::write(pkg.join("otls/a.hda"), "tool").unwrap();
    std::fs::write(
        pkg.join("hpm.toml"),
        "[package]\npath = \"acme/tool\"\nname = \"tool\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let srv = temp_dir.path().join("srv");
    crate::packer::pack(
        &pkg,
        "tool",
        "1.0.0",
        &srv,
        None,
        None,
        &hpm_package::StageConfig::default(),
        crate::packer::ArchiveLayout::default(),
    )
    .unwrap();
    let body = std::fs::read(srv.join("tool-1.0.0.zip")).unwrap();
    let size = body.len() as u64;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 2048];
        let _ = socket.read(&mut buf).await;
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = socket.write_all(head.as_bytes()).await;
        let _ = socket.write_all(&body).await;
        let _ = socket.shutdown().await;
    });

    let root = temp_dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("hpm.toml"),
        format!(
            "[package]\npath = \"acme/app\"\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\"acme/tool\" = {{ url = \"{base}/tool-1.0.0.zip\", version = \"1.0.0\" }}\n"
        ),
    )
    .unwrap();
    let (config, storage) = test_setup(temp_dir.path());
    let seen = Arc::new(std::sync::Mutex::new(Vec::<DownloadProgress>::new()));
    let sink = seen.clone();
    let manager = ProjectManager::new(root, storage, config)
        .unwrap()
        .with_download_progress(Arc::new(move |p: &DownloadProgress| {
            sink.lock().unwrap().push(p.clone());
        }));

    manager.sync_dependencies().await.unwrap();
    {
        let seen = seen.lock().unwrap();
        assert!(!seen.is_empty(), "the sync reported no progress");
        assert!(seen.iter().all(|p| p.package == "acme/tool"), "{seen:?}");
        assert_eq!(
            seen.last().unwrap(),
            &DownloadProgress {
                package: "acme/tool".into(),
                downloaded: size,
                total: Some(size),
            }
        );
    }

    seen.lock().unwrap().clear();
    manager.sync_dependencies().await.unwrap();
    assert!(
        seen.lock().unwrap().is_empty(),
        "an installed package downloaded again"
    );
}

/// Packages a sync downloads in parallel report under their own names,
/// however their reports interleave: each package's byte count only grows,
/// carries its own archive's size and ends on every byte of it.
#[tokio::test(flavor = "multi_thread")]
async fn parallel_downloads_report_progress_per_package() {
    use crate::archive_fetcher::DownloadProgress;
    use std::collections::BTreeMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let temp_dir = TempDir::new().unwrap();
    let srv = temp_dir.path().join("srv");
    let mut sizes = BTreeMap::new();
    for i in 0..3u32 {
        let pkg = temp_dir.path().join(format!("src{i}"));
        std::fs::create_dir_all(pkg.join("otls")).unwrap();
        // Incompressible bytes of a different length per package, so each
        // archive has its own size and a report under the wrong name shows.
        let mut state = 0x9e37_79b9u32 ^ (i + 1);
        let noise: Vec<u8> = (0..32 * 1024 * (i + 1))
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        std::fs::write(pkg.join("otls/a.hda"), noise).unwrap();
        std::fs::write(
            pkg.join("hpm.toml"),
            format!("[package]\npath = \"acme/p{i}\"\nname = \"p{i}\"\nversion = \"1.0.0\"\n"),
        )
        .unwrap();
        crate::packer::pack(
            &pkg,
            &format!("p{i}"),
            "1.0.0",
            &srv,
            None,
            None,
            &hpm_package::StageConfig::default(),
            crate::packer::ArchiveLayout::default(),
        )
        .unwrap();
        let size = std::fs::metadata(srv.join(format!("p{i}-1.0.0.zip")))
            .unwrap()
            .len();
        sizes.insert(format!("acme/p{i}"), size);
    }

    // Every body is sent in two halves with a pause between, so the
    // downloads overlap and their reports interleave.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    {
        let srv = srv.clone();
        tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                let srv = srv.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 2048];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let file = request
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or("/")
                        .trim_start_matches('/')
                        .to_string();
                    let body = std::fs::read(srv.join(&file)).unwrap_or_default();
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let (first, rest) = body.split_at(body.len() / 2);
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(first).await;
                    let _ = socket.flush().await;
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    let _ = socket.write_all(rest).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
    }

    let root = temp_dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    let deps: String = (0..3)
        .map(|i| {
            format!("\"acme/p{i}\" = {{ url = \"{base}/p{i}-1.0.0.zip\", version = \"1.0.0\" }}\n")
        })
        .collect();
    std::fs::write(
        root.join("hpm.toml"),
        format!(
            "[package]\npath = \"acme/app\"\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}"
        ),
    )
    .unwrap();
    let (config, storage) = test_setup(temp_dir.path());
    let seen = Arc::new(std::sync::Mutex::new(Vec::<DownloadProgress>::new()));
    let sink = seen.clone();
    let outcomes = ProjectManager::new(root, storage, config)
        .unwrap()
        .with_download_progress(Arc::new(move |p: &DownloadProgress| {
            sink.lock().unwrap().push(p.clone());
        }))
        .sync_dependencies()
        .await
        .unwrap();
    assert_eq!(outcomes.len(), 3);

    let mut by_package: BTreeMap<String, Vec<DownloadProgress>> = BTreeMap::new();
    for report in seen.lock().unwrap().iter() {
        by_package
            .entry(report.package.clone())
            .or_default()
            .push(report.clone());
    }
    assert_eq!(
        by_package.keys().collect::<Vec<_>>(),
        sizes.keys().collect::<Vec<_>>()
    );
    for (name, reports) in &by_package {
        let size = sizes[name];
        assert!(
            reports
                .windows(2)
                .all(|w| w[0].downloaded <= w[1].downloaded),
            "{name} went backwards: {reports:?}"
        );
        assert!(
            reports.iter().all(|p| p.total == Some(size)),
            "{name} reported another size than its own {size}: {reports:?}"
        );
        assert_eq!(reports.last().unwrap().downloaded, size, "{name}");
    }
}

/// A project's `hpm.lock` records each package's tree checksum; a sync
/// installs exactly the bytes the lock recorded.
mod lock_enforcement {
    use super::*;
    use crate::lock::{LockFile, LockedDependency, LockedSource};

    const MANIFEST: &str = "[package]\npath = \"studio/proj\"\nname = \"proj\"\nversion = \"0.1.0\"\n\n[dependencies]\n\"acme/tools\" = { url = \"https://example.invalid/tools.zip\", version = \"1.0.0\" }\n";
    const TOOLS_MANIFEST: &str =
        "[package]\npath = \"acme/tools\"\nname = \"Tools\"\nversion = \"1.0.0\"\n";

    /// A zip of `acme/tools@1.0.0` whose payload file holds `payload`.
    fn tools_zip(payload: &str) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("tools/hpm.toml", options).unwrap();
            zip.write_all(TOOLS_MANIFEST.as_bytes()).unwrap();
            zip.start_file("tools/data.txt", options).unwrap();
            zip.write_all(payload.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    /// The tree checksum the lock records for the archive `tools_zip(payload)`.
    fn tools_checksum(payload: &str) -> String {
        let dir = TempDir::new().unwrap();
        std::fs::write(dir.path().join("hpm.toml"), TOOLS_MANIFEST).unwrap();
        std::fs::write(dir.path().join("data.txt"), payload).unwrap();
        crate::tree_hash::hash_tree(dir.path()).unwrap()
    }

    /// Serve `tools_zip(payload)` from the download cache (no network).
    fn cache_archive(temp: &TempDir, payload: &str) {
        let cache = temp.path().join(".hpm").join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("acme-tools-1.0.0"), tools_zip(payload)).unwrap();
    }

    fn write_lock(temp: &TempDir, checksum: Option<String>) {
        let mut lock = LockFile::new("proj".into(), "0.1.0".into());
        lock.add_dependency(
            "acme/tools".into(),
            LockedDependency {
                version: "1.0.0".into(),
                checksum,
                source: LockedSource::url(
                    "https://example.invalid/tools.zip".to_string(),
                    "1.0.0".to_string(),
                ),
            },
        );
        lock.save(&temp.path().join("project").join("hpm.lock"))
            .unwrap();
    }

    fn manager_at(temp: &TempDir, manifest: Option<&str>) -> ProjectManager {
        let (config, storage) = test_setup(temp.path());
        let root = temp.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        if let Some(m) = manifest {
            std::fs::write(root.join("hpm.toml"), m).unwrap();
        }
        ProjectManager::new(root, storage, config).unwrap()
    }

    fn data(manager: &ProjectManager) -> String {
        let installed = manager.storage_manager.list_installed().unwrap();
        let pkg = installed
            .iter()
            .find(|p| p.manifest.package.path.as_str() == "acme/tools")
            .expect("acme/tools installed");
        std::fs::read_to_string(pkg.install_path.join("data.txt")).unwrap()
    }

    /// The bytes the lock recorded install on a machine that has never seen
    /// the package, and a second sync reuses them.
    #[tokio::test]
    async fn the_locked_bytes_install_on_a_fresh_machine_and_are_reused() {
        let temp = TempDir::new().unwrap();
        let manager = manager_at(&temp, Some(MANIFEST));
        cache_archive(&temp, "release bytes");
        write_lock(&temp, Some(tools_checksum("release bytes")));

        manager.sync_dependencies().await.unwrap();
        assert_eq!(data(&manager), "release bytes");
        manager.sync_dependencies().await.unwrap();
        assert_eq!(data(&manager), "release bytes");
    }

    /// Bytes other than the locked ones (a registry or mirror that swapped
    /// the archive) never install: the sync fails and the store keeps no
    /// copy of them.
    #[tokio::test]
    async fn bytes_other_than_the_locked_ones_are_refused() {
        let temp = TempDir::new().unwrap();
        let manager = manager_at(&temp, Some(MANIFEST));
        cache_archive(&temp, "swapped bytes");
        write_lock(&temp, Some(tools_checksum("release bytes")));

        let result = manager.sync_dependencies().await;
        assert!(result.is_err(), "installed bytes the lock did not record");
        assert!(
            manager
                .storage_manager
                .list_installed()
                .unwrap()
                .iter()
                .all(|p| p.manifest.package.path.as_str() != "acme/tools"),
            "the swapped bytes stayed in the store"
        );
    }

    /// A store copy that differs from the lock (installed earlier, by a
    /// project without this lock) is not reused.
    #[tokio::test]
    async fn a_store_copy_differing_from_the_lock_is_not_reused() {
        let temp = TempDir::new().unwrap();
        let manager = manager_at(&temp, Some(MANIFEST));
        cache_archive(&temp, "swapped bytes");
        manager.sync_dependencies().await.unwrap();
        assert_eq!(data(&manager), "swapped bytes");

        write_lock(&temp, Some(tools_checksum("release bytes")));
        assert!(
            manager.sync_dependencies().await.is_err(),
            "reused a store copy the lock did not record"
        );
    }
}

/// Links in a project's own tree: the project may live behind a linked
/// parent directory, but the `.hpm` tree hpm writes into is its own.
#[cfg(unix)]
mod project_tree_links {
    use super::*;

    const MANIFEST: &str =
        "[package]\npath = \"studio/proj\"\nname = \"proj\"\nversion = \"0.1.0\"\n";

    /// A project opened through a symlinked parent (a studio's linked
    /// projects folder, macOS's `/tmp`) syncs and writes its lock as usual.
    #[tokio::test]
    async fn a_project_behind_a_linked_parent_syncs() {
        let temp = TempDir::new().unwrap();
        let real = temp.path().join("real-projects");
        std::fs::create_dir_all(real.join("proj")).unwrap();
        std::fs::write(real.join("proj/hpm.toml"), MANIFEST).unwrap();
        let linked = temp.path().join("projects");
        std::os::unix::fs::symlink(&real, &linked).unwrap();

        let (config, storage) = test_setup(temp.path());
        let manager = ProjectManager::new(linked.join("proj"), storage, config).unwrap();
        manager.sync_dependencies().await.unwrap();
        crate::lock::LockFile::new("proj".into(), "0.1.0".into())
            .save(&linked.join("proj/hpm.lock"))
            .unwrap();
        assert!(real.join("proj/.hpm/packages").is_dir());
        assert!(real.join("proj/hpm.lock").is_file());
    }

    /// A link planted where a save stages its temporary file never makes
    /// the save write through it: the link's target is untouched.
    #[test]
    fn a_planted_tmp_link_is_not_written_through() {
        let temp = TempDir::new().unwrap();
        let victim = temp.path().join("victim.txt");
        std::fs::write(&victim, "user data").unwrap();
        let project = temp.path().join("proj");
        std::fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink(&victim, project.join("hpm.lock.tmp")).unwrap();

        let _ = crate::lock::LockFile::new("proj".into(), "0.1.0".into())
            .save(&project.join("hpm.lock"));
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "user data");
        assert!(
            !std::fs::symlink_metadata(project.join("hpm.lock"))
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false),
            "hpm.lock became a link"
        );
    }

    /// A project whose `.hpm/packages` (or `.hpm`) is a link elsewhere is
    /// refused before hpm writes or deletes anything there.
    #[tokio::test]
    async fn a_linked_project_packages_dir_is_refused() {
        for linked in [".hpm/packages", ".hpm"] {
            let temp = TempDir::new().unwrap();
            let elsewhere = temp.path().join("elsewhere");
            std::fs::create_dir_all(&elsewhere).unwrap();
            std::fs::write(elsewhere.join("users-package.json"), "{}").unwrap();
            let project = temp.path().join("proj");
            std::fs::create_dir_all(project.join(".hpm")).unwrap();
            std::fs::write(project.join("hpm.toml"), MANIFEST).unwrap();
            if linked == ".hpm" {
                std::fs::remove_dir(project.join(".hpm")).unwrap();
                std::fs::create_dir_all(elsewhere.join("packages")).unwrap();
                std::fs::write(elsewhere.join("packages/users-package.json"), "{}").unwrap();
            }
            std::os::unix::fs::symlink(&elsewhere, project.join(linked)).unwrap();

            let (config, storage) = test_setup(temp.path());
            let synced = match ProjectManager::new(project.clone(), storage, config) {
                Ok(manager) => manager.sync_dependencies().await.map(|_| ()),
                Err(e) => Err(e),
            };
            assert!(synced.is_err(), "{linked}: a linked tree was accepted");
            assert!(
                elsewhere.join("users-package.json").exists(),
                "{linked}: deleted"
            );
            assert!(
                linked != ".hpm" || elsewhere.join("packages/users-package.json").exists(),
                "{linked}: deleted"
            );
        }
    }
}

/// A project gets the packages its packages require, not only the ones it
/// lists (hpm#17: TumbleRig 1.25 installed with the CLI loaded without the
/// kit it requires).
mod required_packages {
    use super::*;
    use crate::lock::LockFile;
    use std::process::Command;

    const RIG: &str = "tumblehead/rig";
    const KIT: &str = "tumbletrove/kit";
    const KITS: [&str; 3] = ["0.2.0", "0.3.0", "0.4.0"];

    fn git(dir: &Path, args: &[&str]) {
        let status = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .status()
            .expect("git runs");
        assert!(status.success(), "git {args:?} failed");
    }

    fn package_toml(path: &str, version: &str, deps: &str) -> String {
        format!(
            "[package]\npath = \"{path}\"\nname = \"x\"\nversion = \"{version}\"\n\n[dependencies]\n{deps}"
        )
    }

    /// A zip of `path@version` carrying `hpm.toml` with `deps`.
    fn zip_of(path: &str, version: &str, deps: &str) -> Vec<u8> {
        use std::io::Write;
        let slug = path.split('/').nth(1).unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(format!("{slug}/hpm.toml"), options).unwrap();
            zip.write_all(package_toml(path, version, deps).as_bytes())
                .unwrap();
            zip.start_file(format!("{slug}/data.txt"), options).unwrap();
            zip.write_all(format!("{path} {version}").as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    /// A git index offering rig 1.25.4 (requiring kit >=0.3.0) and kit
    /// 0.2.0, 0.3.0 and 0.4.0, with every archive in the download cache, so
    /// nothing touches the network. Returns the index path.
    /// A published version: name, version, and its `(name, requirement)`s.
    type Published<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

    /// A git index on disk offering each `(name, version, deps)`, with every
    /// archive in the download cache, so nothing touches the network.
    /// Returns the index path.
    fn index_of(temp: &TempDir, packages: &[Published<'_>]) -> std::path::PathBuf {
        let work = temp.path().join("index-work");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::write(work.join("config.json"), "{}").unwrap();
        let cache = temp.path().join(".hpm").join("cache");
        std::fs::create_dir_all(&cache).unwrap();
        let mut lines: std::collections::BTreeMap<&str, Vec<String>> = Default::default();
        for (name, version, deps) in packages {
            let reqs: Vec<String> = deps
                .iter()
                .map(|(n, r)| format!(r#"{{"name":"{n}","req":"{r}"}}"#))
                .collect();
            lines.entry(name).or_default().push(format!(
                r#"{{"name":"{name}","vers":"{version}","deps":[{}],"dl":"https://example.invalid/{}-{version}.zip","yanked":false}}"#,
                reqs.join(","),
                name.replace('/', "-")
            ));
            let toml: String = deps
                .iter()
                .map(|(n, r)| format!("\"{n}\" = \"{r}\"\n"))
                .collect();
            std::fs::write(
                cache.join(format!("{}-{version}", name.replace('/', "-"))),
                zip_of(name, version, &toml),
            )
            .unwrap();
        }
        for (name, entries) in lines {
            let file = work.join(format!("{name}.json"));
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, entries.join("\n") + "\n").unwrap();
        }
        git(&work, &["init", "-q", "-b", "main"]);
        git(&work, &["add", "."]);
        git(&work, &["commit", "-q", "-m", "index"]);
        let bare = temp.path().join("index.git");
        git(
            temp.path(),
            &[
                "clone",
                "-q",
                "--bare",
                work.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );
        bare
    }

    /// rig 1.25.4 (requiring kit >=0.3.0) and kit 0.2.0, 0.3.0 and 0.4.0.
    fn world(temp: &TempDir) -> std::path::PathBuf {
        let mut packages: Vec<Published<'_>> = vec![(RIG, "1.25.4", &[(KIT, ">=0.3.0")])];
        for v in KITS {
            packages.push((KIT, v, &[]));
        }
        index_of(temp, &packages)
    }

    fn project(temp: &TempDir, index: &Path, deps: &str) -> ProjectManager {
        let (config, storage) = test_setup(temp.path());
        let root = temp.path().join("project");
        std::fs::create_dir_all(&root).unwrap();
        let url = index.to_string_lossy().replace('\\', "/");
        std::fs::write(
            root.join("hpm.toml"),
            format!(
                "{}\n[[registries]]\nname = \"studio\"\nurl = \"{url}\"\ntype = \"git\"\n",
                package_toml("studio/shot", "0.1.0", deps)
            ),
        )
        .unwrap();
        ProjectManager::new(root, storage, config).unwrap()
    }

    fn versions(outcomes: &[(String, InstallOutcome)]) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = outcomes
            .iter()
            .map(|(n, o)| (n.clone(), o.package.version.clone()))
            .collect();
        v.sort();
        v
    }

    fn pair(name: &str, version: &str) -> (String, String) {
        (name.to_string(), version.to_string())
    }

    async fn lock_after(
        manager: &ProjectManager,
        outcomes: &[(String, InstallOutcome)],
    ) -> LockFile {
        let manifest = manager.load_project_manifest().unwrap().unwrap();
        manager.lock_file(&manifest, outcomes, None).await.unwrap()
    }

    /// The issue's case: listing rig alone installs kit too, at the newest
    /// version rig accepts, with its own Houdini package file and lock
    /// entry.
    #[tokio::test]
    async fn a_required_package_is_installed_loaded_and_locked() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");

        let outcomes = manager.sync_dependencies().await.unwrap();

        assert_eq!(
            versions(&outcomes),
            vec![pair(RIG, "1.25.4"), pair(KIT, "0.4.0")]
        );
        let packages = &manager.project_paths.packages_dir;
        assert!(
            packages.join("tumbletrove.kit.json").is_file(),
            "kit is loaded by Houdini"
        );
        let lock = lock_after(&manager, &outcomes).await;
        let kit = lock.get_dependency(KIT).expect("kit is locked");
        assert_eq!(kit.version, "0.4.0");
        assert!(kit.checksum.is_some());
    }

    /// A required package keeps the version the lock recorded while it
    /// still fits; a refresh (`hpm update`) moves it to the newest.
    #[tokio::test]
    async fn the_lock_keeps_a_required_version_until_a_refresh() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(
            &temp,
            &index,
            "\"tumblehead/rig\" = \"1.25.4\"\n\"tumbletrove/kit\" = \"0.3.0\"\n",
        );
        // Lock kit at 0.3.0 by listing it, then stop listing it.
        let first = manager.sync_dependencies().await.unwrap();
        let lock = lock_after(&manager, &first).await;
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");

        let kept = manager
            .sync_dependencies_with_lock(Some(&lock), false)
            .await
            .unwrap();
        assert_eq!(
            versions(&kept),
            vec![pair(RIG, "1.25.4"), pair(KIT, "0.3.0")]
        );

        let frozen = manager
            .sync_dependencies_with_lock(Some(&lock), true)
            .await
            .unwrap();
        assert_eq!(
            versions(&frozen),
            versions(&kept),
            "a frozen sync keeps it too"
        );

        let refreshed = manager
            .sync_dependencies_with(
                Some(&lock),
                SyncOptions {
                    refresh: true,
                    ..SyncOptions::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            versions(&refreshed),
            vec![pair(RIG, "1.25.4"), pair(KIT, "0.4.0")]
        );
    }

    /// A required version the lock recorded that the set no longer fits
    /// (rig now needs a newer kit) is chosen anew, but a frozen sync,
    /// which must install what the lock says, fails instead.
    #[tokio::test]
    async fn a_locked_version_that_no_longer_fits_is_replaced_unless_frozen() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        // Lock kit at 0.2.0, which rig does not accept.
        let manager = project(&temp, &index, "\"tumbletrove/kit\" = \"0.2.0\"\n");
        let first = manager.sync_dependencies().await.unwrap();
        let lock = lock_after(&manager, &first).await;
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");

        let err = manager
            .sync_dependencies_with_lock(Some(&lock), true)
            .await
            .unwrap_err();
        assert!(matches!(err, ProjectError::Resolution(_)), "{err}");

        let replaced = manager
            .sync_dependencies_with_lock(Some(&lock), false)
            .await
            .unwrap();
        assert_eq!(
            versions(&replaced),
            vec![pair(RIG, "1.25.4"), pair(KIT, "0.4.0")]
        );
    }

    fn excluding(names: &[&str]) -> SyncOptions {
        SyncOptions {
            excluded: names.iter().map(|n| n.to_string()).collect(),
            ..SyncOptions::default()
        }
    }

    /// A required package the embedder excludes (switched off, or one the
    /// account may not use) is neither installed nor loaded nor locked,
    /// and a locked version of it is not brought back.
    #[tokio::test]
    async fn an_excluded_required_package_is_not_installed() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");
        // Installed and locked with kit, then kit is switched off.
        let first = manager.sync_dependencies().await.unwrap();
        let lock = lock_after(&manager, &first).await;
        let kit_json = manager
            .project_paths
            .packages_dir
            .join("tumbletrove.kit.json");
        assert!(kit_json.is_file());

        let outcomes = manager
            .sync_dependencies_with(Some(&lock), excluding(&[KIT]))
            .await
            .unwrap();

        assert_eq!(versions(&outcomes), vec![pair(RIG, "1.25.4")]);
        assert!(!kit_json.exists(), "an excluded package is not loaded");
        assert!(
            lock_after(&manager, &outcomes)
                .await
                .get_dependency(KIT)
                .is_none()
        );
    }

    /// An excluded required package needs no registry: a project whose
    /// listed packages are in the store syncs offline.
    #[tokio::test]
    async fn an_excluded_required_package_needs_no_registry() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");
        manager
            .sync_dependencies_with(None, excluding(&[KIT]))
            .await
            .unwrap();
        let gone = temp.path().join("no-such-index.git");
        let manager = project(&temp, &gone, "\"tumblehead/rig\" = \"1.25.4\"\n");

        let offline = manager
            .sync_dependencies_with(None, excluding(&[KIT]))
            .await
            .unwrap();

        assert_eq!(versions(&offline), vec![pair(RIG, "1.25.4")]);
        assert!(
            manager.sync_dependencies().await.is_err(),
            "without the exclusion the sync must look kit up, and cannot"
        );
    }

    /// The manifest wins: a listed package is installed even if excluded.
    #[tokio::test]
    async fn a_listed_package_is_installed_even_if_excluded() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(
            &temp,
            &index,
            "\"tumblehead/rig\" = \"1.25.4\"\n\"tumbletrove/kit\" = \"0.3.0\"\n",
        );

        let outcomes = manager
            .sync_dependencies_with(None, excluding(&[KIT]))
            .await
            .unwrap();

        assert_eq!(
            versions(&outcomes),
            vec![pair(RIG, "1.25.4"), pair(KIT, "0.3.0")]
        );
    }

    mod properties {
        use super::*;

        const CORE: &str = "tumbletrove/core";

        /// rig needs kit and core; kit 0.4.0 needs a newer core than 0.3.0.
        fn deep_world(temp: &TempDir) -> std::path::PathBuf {
            index_of(
                temp,
                &[
                    (RIG, "1.25.4", &[(KIT, ">=0.3.0"), (CORE, ">=1.0.0")]),
                    (KIT, "0.3.0", &[(CORE, ">=1.0.0")]),
                    (KIT, "0.4.0", &[(CORE, ">=1.1.0")]),
                    (CORE, "1.0.0", &[]),
                    (CORE, "1.1.0", &[]),
                ],
            )
        }

        fn json_of(name: &str) -> String {
            format!("{}.json", name.replace('/', "."))
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(24))]

            /// Whatever the project lists, excludes and has locked, a sync
            /// that succeeds installs a complete, minimal set that leaves
            /// the excluded out: no excluded package it does not list is
            /// installed; every installed package is listed or required by
            /// another; every requirement on a package not excluded is met
            /// by what is installed; and exactly the installed packages get
            /// a Houdini package file and a lock entry. A sync that fails
            /// fails on the requirements, before installing.
            #[test]
            fn prop_a_sync_installs_what_is_required_and_nothing_excluded(
                kit in prop::option::of(prop::sample::select(vec!["0.3.0", "0.4.0"])),
                core in prop::option::of(prop::sample::select(vec!["1.0.0", "1.1.0"])),
                exclude_kit in any::<bool>(),
                exclude_core in any::<bool>(),
                locked_first in any::<bool>(),
            ) {
                let temp = TempDir::new().unwrap();
                let index = deep_world(&temp);
                let mut deps = format!("\"{RIG}\" = \"1.25.4\"\n");
                if let Some(v) = kit {
                    deps.push_str(&format!("\"{KIT}\" = \"{v}\"\n"));
                }
                if let Some(v) = core {
                    deps.push_str(&format!("\"{CORE}\" = \"{v}\"\n"));
                }
                let listed: Vec<&str> = [Some(RIG), kit.map(|_| KIT), core.map(|_| CORE)]
                    .into_iter()
                    .flatten()
                    .collect();
                let excluded: Vec<&str> = [exclude_kit.then_some(KIT), exclude_core.then_some(CORE)]
                    .into_iter()
                    .flatten()
                    .collect();
                let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();

                // Optionally install everything first, so the lock and the
                // package files hold packages the exclusion must drop.
                let manager = project(&temp, &index, &format!("\"{RIG}\" = \"1.25.4\"\n"));
                let lock = if locked_first {
                    let first = runtime.block_on(manager.sync_dependencies()).unwrap();
                    Some(runtime.block_on(lock_after(&manager, &first)))
                } else {
                    None
                };
                let manager = project(&temp, &index, &deps);
                let result = runtime.block_on(manager.sync_dependencies_with(lock.as_ref(), excluding(&excluded)));

                let outcomes = match result {
                    Ok(outcomes) => outcomes,
                    Err(e) => {
                        prop_assert!(matches!(e, ProjectError::Resolution(_)), "{e}");
                        return Ok(());
                    }
                };
                let installed: Vec<(String, String)> = versions(&outcomes);
                let version_of = |name: &str| installed.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
                let manifests: Vec<&hpm_package::PackageManifest> =
                    outcomes.iter().map(|(_, o)| &o.package.manifest).collect();

                for (name, _) in &installed {
                    prop_assert!(
                        listed.contains(&name.as_str()) || !excluded.contains(&name.as_str()),
                        "{name} is excluded but was installed"
                    );
                    prop_assert!(
                        listed.contains(&name.as_str())
                            || manifests.iter().any(|m| m.dependencies.contains_key(name)),
                        "{name} was installed but nothing requires it"
                    );
                }
                for m in &manifests {
                    for dep in crate::registry::closure::registry_requirements(m) {
                        if excluded.contains(&dep.name.as_str()) && !listed.contains(&dep.name.as_str()) {
                            continue;
                        }
                        let v = version_of(&dep.name);
                        prop_assert!(v.is_some(), "{} requires {}, which is not installed", m.package.path, dep.name);
                        let req = crate::registry::solve::requirement(&dep.req).unwrap();
                        prop_assert!(
                            req.matches(&semver::Version::parse(&v.unwrap()).unwrap()),
                            "{} requires {} {}", m.package.path, dep.name, dep.req
                        );
                    }
                }
                let packages_dir = &manager.project_paths.packages_dir;
                for name in [RIG, KIT, CORE] {
                    prop_assert_eq!(
                        packages_dir.join(json_of(name)).is_file(),
                        version_of(name).is_some(),
                        "{}: a Houdini package file exactly when installed", name
                    );
                }
                let lock = runtime.block_on(lock_after(&manager, &outcomes));
                let mut locked: Vec<String> = lock.dependencies.keys().cloned().collect();
                locked.sort();
                let names: Vec<String> = installed.iter().map(|(n, _)| n.clone()).collect();
                prop_assert_eq!(locked, names, "a lock entry exactly when installed");
            }
        }
    }

    /// A frozen sync refuses a required package the lock does not pin.
    #[tokio::test]
    async fn a_frozen_sync_refuses_an_unlocked_required_package() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");
        let mut lock = LockFile::new("x".into(), "0.1.0".into());
        let rig_only = {
            let other = TempDir::new().unwrap();
            let idx = world(&other);
            let m = project(&other, &idx, "\"tumblehead/rig\" = \"1.25.4\"\n");
            let o = m.sync_dependencies().await.unwrap();
            lock_after(&m, &o).await
        };
        lock.add_dependency(RIG.into(), rig_only.get_dependency(RIG).unwrap().clone());

        let err = manager
            .sync_dependencies_with_lock(Some(&lock), true)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ProjectError::FrozenLockIncomplete { name } if name == KIT),
            "{err}"
        );
    }

    /// A requirement the project's own pin does not meet fails the sync,
    /// naming both, before anything is installed.
    #[tokio::test]
    async fn a_pin_that_breaks_a_requirement_fails_before_installing() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(
            &temp,
            &index,
            "\"tumblehead/rig\" = \"1.25.4\"\n\"tumbletrove/kit\" = \"0.2.0\"\n",
        );

        let err = manager.sync_dependencies().await.unwrap_err();

        let text = err.to_string();
        assert!(matches!(err, ProjectError::Resolution(_)), "{text}");
        assert!(text.contains(KIT) && text.contains(RIG), "{text}");
        assert!(manager.storage_manager.list_installed().unwrap().is_empty());
    }

    /// A path dependency brings what its `hpm.toml` requires: a dev rig
    /// still gets its kit.
    #[tokio::test]
    async fn a_path_dependency_brings_its_requirements() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let dev = temp.path().join("rig-dev");
        std::fs::create_dir_all(dev.join("otls")).unwrap();
        std::fs::write(dev.join("otls/rig.hda"), "dev").unwrap();
        std::fs::write(
            dev.join("hpm.toml"),
            package_toml(RIG, "1.26.0", "\"tumbletrove/kit\" = \"^0.3\"\n"),
        )
        .unwrap();
        let path = dev.to_string_lossy().replace('\\', "/");
        let manager = project(
            &temp,
            &index,
            &format!("\"tumblehead/rig\" = {{ path = \"{path}\" }}\n"),
        );

        let outcomes = manager.sync_dependencies().await.unwrap();

        assert_eq!(
            versions(&outcomes),
            vec![pair(RIG, "1.26.0"), pair(KIT, "0.3.0")]
        );
    }

    /// Once nothing requires a package, the next sync stops loading it.
    #[tokio::test]
    async fn a_package_no_longer_required_stops_loading() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");
        manager.sync_dependencies().await.unwrap();
        let kit_json = manager
            .project_paths
            .packages_dir
            .join("tumbletrove.kit.json");
        assert!(kit_json.is_file());

        let manager = project(&temp, &index, "");
        manager.sync_dependencies().await.unwrap();

        assert!(!kit_json.exists());
    }

    /// An installed, locked project syncs again without its registry: the
    /// pins and the locked required versions come from the store.
    #[tokio::test]
    async fn an_installed_locked_project_syncs_without_the_registry() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let manager = project(&temp, &index, "\"tumblehead/rig\" = \"1.25.4\"\n");
        let first = manager.sync_dependencies().await.unwrap();
        let lock = lock_after(&manager, &first).await;
        let gone = temp.path().join("no-such-index.git");
        let manager = project(&temp, &gone, "\"tumblehead/rig\" = \"1.25.4\"\n");

        let again = manager
            .sync_dependencies_with_lock(Some(&lock), true)
            .await
            .unwrap();

        assert_eq!(versions(&again), versions(&first));
    }

    /// A dev-copy sync (including a native package downgraded from `link = true`)
    /// reports every non-ignored linked folder in `InstallOutcome::skipped_links`
    /// on both the initial copy and subsequent cache-hit launches. A true
    /// `link = true` pure-data dev install follows the workspace directly and
    /// reports nothing.
    #[tokio::test]
    async fn dev_copy_sync_reports_linked_folder_on_first_and_reused_launch() {
        let temp = TempDir::new().unwrap();
        let index = world(&temp);
        let external = temp.path().join("main-checkout-bin");
        std::fs::create_dir_all(&external).unwrap();
        std::fs::write(external.join("plugin.dll"), b"dll").unwrap();

        let make_link = |dest: &Path| {
            std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(&external, dest).unwrap();
            #[cfg(windows)]
            junction::create(&external, dest).unwrap();
        };

        // Native package with `link = true` (downgraded to dev copy, the real
        // TumbleRig worktree scenario).
        let native_pkg = temp.path().join("native-pkg");
        std::fs::create_dir_all(&native_pkg).unwrap();
        std::fs::write(
            native_pkg.join("hpm.toml"),
            r#"[package]
path = "acme/native-rig"
name = "Native Rig"
version = "1.0.0"

[compat]
platforms = ["windows-x86_64", "linux-x86_64", "macos-aarch64"]
"#,
        )
        .unwrap();
        make_link(&native_pkg.join("bin/22.0"));

        // Pure-data package with `link = true` (stays a dev link).
        let data_pkg = temp.path().join("data-pkg");
        std::fs::create_dir_all(&data_pkg).unwrap();
        std::fs::write(
            data_pkg.join("hpm.toml"),
            r#"[package]
path = "acme/data-pkg"
name = "Data Pkg"
version = "1.0.0"
"#,
        )
        .unwrap();
        make_link(&data_pkg.join("extra"));

        let native_path = native_pkg.to_string_lossy().replace('\\', "/");
        let data_path = data_pkg.to_string_lossy().replace('\\', "/");
        let deps = format!(
            "\"acme/native-rig\" = {{ path = \"{native_path}\", link = true }}\n\
             \"acme/data-pkg\" = {{ path = \"{data_path}\", link = true }}\n"
        );
        let manager = project(&temp, &index, &deps);

        let expected = vec![crate::packer::SkippedLink {
            path: "bin/22.0".to_string(),
            kind: crate::packer::SkippedLinkKind::Directory,
        }];

        // First sync materializes the dev copy.
        let first = manager.sync_dependencies().await.unwrap();
        let native_first = first.iter().find(|(n, _)| n == "acme/native-rig").unwrap();
        let data_first = first.iter().find(|(n, _)| n == "acme/data-pkg").unwrap();
        assert_eq!(native_first.1.skipped_links, expected);
        assert!(data_first.1.skipped_links.is_empty());

        // Second sync reuses the content-addressed copy and still warns.
        let second = manager.sync_dependencies().await.unwrap();
        let native_second = second.iter().find(|(n, _)| n == "acme/native-rig").unwrap();
        assert_eq!(
            native_second.1.package.install_path,
            native_first.1.package.install_path
        );
        assert_eq!(native_second.1.skipped_links, expected);
    }
}
