//! License-free conformance test of the generated package files against a
//! real Houdini, via `hconfig`.
//!
//! `HOUDINI_PACKAGE_VERBOSE=1 $HFS/bin/hconfig` prints a package log on
//! stderr whose `Resolved variables:` block shows the final value of every
//! variable defined by package files — including custom vars — without
//! needing a license. The test writes a project's package files through
//! the real emission path (per-package manifests plus the project
//! overrides manifest), points `HOUDINI_PACKAGE_DIR` at them, and asserts
//! the values Houdini actually resolves.
//!
//! This exists because the emission layer was validated for years against
//! its own JSON output while Houdini silently ignored `method` on
//! flat-string custom vars; only a real Houdini can keep that assumption
//! honest. The test skips (passing, with a note) when no Houdini
//! installation is found — set `HFS` to point at one explicitly, or rely
//! on the platform-standard install locations.

use super::tests::test_setup;
use super::*;
use hpm_package::{EnvMethod, ManifestEnvEntry, PackagePath};
use indexmap::IndexMap;
use std::collections::HashMap as StdHashMap;
use std::path::Path;
use tempfile::TempDir;

fn hconfig_path(hfs: &Path) -> PathBuf {
    let exe = if cfg!(windows) {
        "hconfig.exe"
    } else {
        "hconfig"
    };
    hfs.join("bin").join(exe)
}

/// Build an `hconfig` command isolated from the host user's Houdini preferences
/// directory (`HOUDINI_USER_PREF_DIR`), so user-installed packages (such as a
/// personal `ocio.json` shadowing `$HFS/packages/ocio.json`) cannot inject
/// unrelated warnings or variable overrides into conformance assertions.
fn hconfig_command(hfs: &Path, packages_dir: &Path, temp_root: &Path) -> std::process::Command {
    // Houdini ignores a value without `__HVER__` (it expands to e.g.
    // `houdini22.0`) and falls back to the real user's folder.
    let user_pref_dir = temp_root.join("houdini__HVER__");
    let mut cmd = std::process::Command::new(hconfig_path(hfs));
    cmd.env("HFS", hfs)
        .env("HOUDINI_PACKAGE_DIR", packages_dir)
        .env("HOUDINI_USER_PREF_DIR", &user_pref_dir)
        .env("HOUDINI_PACKAGE_VERBOSE", "1");
    cmd
}

/// Locate a Houdini HFS root: `$HFS` first, then the platform-standard
/// install locations, newest-looking directory first (byte-wise descending
/// name sort — good enough to pick a working install).
fn find_hfs() -> Option<PathBuf> {
    if let Ok(hfs) = std::env::var("HFS") {
        let hfs = PathBuf::from(hfs);
        if hconfig_path(&hfs).exists() {
            return Some(hfs);
        }
    }

    // (scan root, dir-name prefix, path from install dir to HFS)
    let locations: &[(&str, &str, &str)] = if cfg!(target_os = "macos") {
        &[(
            "/Applications/Houdini",
            "Houdini",
            "Frameworks/Houdini.framework/Versions/Current/Resources",
        )]
    } else if cfg!(windows) {
        // The SideFX launcher installs to `C:\Houdini <ver>`; the plain
        // installer defaults to Program Files.
        &[
            (r"C:\", "Houdini ", ""),
            (r"C:\Program Files\Side Effects Software", "Houdini", ""),
        ]
    } else {
        &[("/opt", "hfs", "")]
    };

    for (root, prefix, suffix) in locations {
        let Ok(entries) = std::fs::read_dir(root) else {
            continue;
        };
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.starts_with(prefix))
            .collect();
        names.sort_by(|a, b| b.as_bytes().cmp(a.as_bytes()));

        if let Some(hfs) = names
            .into_iter()
            .map(|name| Path::new(root).join(name).join(suffix))
            .find(|hfs| hconfig_path(hfs).exists())
        {
            return Some(hfs);
        }
    }
    None
}

/// Parse the `Resolved variables:` block of the verbose package log into
/// `name -> elements`. Single-line vars (`    NAME : value`) yield one
/// element; list vars put each element on its own 8-space-indented line.
fn parse_resolved_vars(log: &str) -> StdHashMap<String, Vec<String>> {
    let mut vars = StdHashMap::new();
    let Some(start) = log.find("Resolved variables:") else {
        return vars;
    };
    let mut current: Option<String> = None;
    for line in log[start..].lines().skip(1) {
        if line.starts_with("Loading Info:") {
            break;
        }
        if let Some(element) = line.strip_prefix("        ") {
            let element = element.trim();
            // "&" is Houdini's default-path marker, not a real element.
            if element.is_empty() || element == "&" {
                continue;
            }
            if let Some(name) = &current {
                vars.get_mut(name)
                    .expect("current var was inserted when seen")
                    .push(element.to_string());
            }
        } else if let Some(header) = line.strip_prefix("    ") {
            // Variable names cannot contain ':', so the first ':' splits
            // name from (optional inline) value.
            if let Some((name, value)) = header.split_once(':') {
                let name = name.trim().to_string();
                let value = value.trim();
                let elements = if value.is_empty() {
                    Vec::new()
                } else {
                    vec![value.to_string()]
                };
                vars.insert(name.clone(), elements);
                current = Some(name);
            }
        }
    }
    vars
}

fn runtime_entry(method: EnvMethod, value: &str) -> ManifestEnvEntry {
    ManifestEnvEntry {
        method,
        value: Some(value.into()),
        required: false,
    }
}

/// End-to-end: two packages sharing a variable, plus project overrides in
/// every method, resolved by a real Houdini.
///
/// Regression for the flat-string emission bug: with the pre-0.28 format,
/// Houdini logged `WARNING: var HPMT_CONF_SHARED overwritten` and the
/// project override clobbered both package values.
#[test]
fn houdini_resolves_generated_packages_per_method() {
    let Some(hfs) = find_hfs() else {
        // HPM_REQUIRE_HOUDINI turns the skip into a failure so CI (whose
        // workers all have Houdini) cannot silently lose this coverage.
        assert!(
            std::env::var("HPM_REQUIRE_HOUDINI").is_err(),
            "HPM_REQUIRE_HOUDINI is set but no Houdini installation was found"
        );
        eprintln!(
            "SKIPPED houdini conformance test: no Houdini installation found \
             (set HFS to enable it)"
        );
        return;
    };

    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let pm = ProjectManager::new(project_root, storage_manager, config).unwrap();

    // Project overrides: one per method, plus a var with no override and
    // an override for a var no package declares.
    let mut overrides = IndexMap::new();
    overrides.insert(
        "HPMT_CONF_SHARED".to_string(),
        runtime_entry(EnvMethod::Append, "project-shared"),
    );
    overrides.insert(
        "HPMT_CONF_PRE".to_string(),
        runtime_entry(EnvMethod::Prepend, "project-pre"),
    );
    overrides.insert(
        "HPMT_CONF_SET".to_string(),
        runtime_entry(EnvMethod::Set, "project-set"),
    );
    overrides.insert(
        "HPMT_CONF_ONLY".to_string(),
        runtime_entry(EnvMethod::Append, "project-only"),
    );

    // Two packages; both declare HPMT_CONF_SHARED. Slugs sort before the
    // `~`-prefixed overrides file, and alpha-tools before zulu-rig.
    let packages = [
        (
            "alpha-tools",
            vec![
                ("HPMT_CONF_SHARED", EnvMethod::Append, "alpha-shared"),
                ("HPMT_CONF_PRE", EnvMethod::Append, "alpha-pre"),
                ("HPMT_CONF_SET", EnvMethod::Set, "alpha-set"),
            ],
        ),
        (
            "zulu-rig",
            vec![
                ("HPMT_CONF_SHARED", EnvMethod::Append, "zulu-shared"),
                ("HPMT_CONF_SOLO", EnvMethod::Append, "zulu-solo"),
            ],
        ),
    ];
    // Conditional values, on alpha-tools only. Both have a matching first
    // branch and an unconditional fallback: exactly one element must fire.
    // (Houdini applies every matching conditional-array element, so the
    // emitted branches carry compiled mutual exclusion; and the fallback
    // must not use the broken `{"true": ...}` encoding, which defines a
    // stray variable named `true` instead.)
    let current_os = if cfg!(target_os = "macos") {
        hpm_package::OsKey::Macos
    } else if cfg!(windows) {
        hpm_package::OsKey::Windows
    } else {
        hpm_package::OsKey::Linux
    };
    let conditional_entry =
        |method: EnvMethod, when: hpm_package::Condition, matched: &str| ManifestEnvEntry {
            method,
            value: Some(hpm_package::EnvValue::Conditional(vec![
                hpm_package::EnvValueBranch {
                    when,
                    set: matched.to_string(),
                },
                hpm_package::EnvValueBranch {
                    when: hpm_package::Condition::default(),
                    set: "fallback-must-not-fire".to_string(),
                },
            ])),
            required: false,
        };
    let version_gated = conditional_entry(
        EnvMethod::Append,
        hpm_package::Condition {
            houdini: Some(hpm_package::HoudiniRange::parse(">=20").unwrap()),
            ..Default::default()
        },
        "version-matched",
    );
    let os_gated = conditional_entry(
        EnvMethod::Append,
        hpm_package::Condition {
            os: Some(current_os),
            ..Default::default()
        },
        "os-matched",
    );

    for (slug, entries) in packages {
        let mut manifest = PackageManifest::new(
            PackagePath::new(format!("studio/{slug}")).unwrap(),
            slug.to_string(),
            "1.0.0".to_string(),
            None,
            Vec::new(),
            None,
        );
        // `PackageManifest::new` defaults `[compat].houdini` to `^21`, which
        // lowers to `enable: houdini_version >= '21' and < '22'`. This test
        // runs against whatever Houdini is installed, so that default makes
        // the fixtures load on 21.x and be skipped everywhere else — the
        // package files contribute nothing, only the (never-gated) overrides
        // file does, and the env-merge assertions below fail for a reason
        // that has nothing to do with merging. Widen it so the fixtures load
        // on any Houdini this test can encounter, while still emitting a real
        // `enable` clause. Verified on 21.0.729 and 22.0.368.
        manifest.compat.houdini = Some(
            hpm_package::HoudiniRange::parse(">=20")
                .expect("conformance fixture range is well-formed"),
        );
        let mut runtime = IndexMap::new();
        for (var, method, value) in entries {
            runtime.insert(var.to_string(), runtime_entry(method, value));
        }
        if slug == "alpha-tools" {
            runtime.insert("HPMT_CONF_VERGATE".to_string(), version_gated.clone());
            runtime.insert("HPMT_CONF_OSGATE".to_string(), os_gated.clone());
        }
        manifest.runtime = runtime;

        let install_path = temp_dir.path().join(format!("{slug}@1.0.0"));
        std::fs::create_dir_all(&install_path).unwrap();
        let installed = InstalledPackage {
            version: "1.0.0".to_string(),
            manifest,
            install_path,
            is_dev: false,
        };
        pm.generate_houdini_manifest_with_python(&installed, None, &overrides)
            .unwrap();
    }
    pm.write_project_overrides_manifest(&overrides).unwrap();

    // hconfig writes the verbose package log to stderr. Its exit status is
    // unreliable (broken help-python setups make it exit non-zero after
    // the log is complete), so key off the log content instead.
    let output = hconfig_command(&hfs, &pm.project_paths.packages_dir, temp_dir.path())
        .output()
        .expect("failed to spawn hconfig");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        log.contains("Resolved variables:"),
        "hconfig produced no package log; output:\n{log}"
    );

    // The emitted format must not trip either failure mode of the old
    // flat-string emission.
    assert!(
        !log.contains("Unsupported method value"),
        "Houdini rejected an emitted method:\n{log}"
    );
    // Serialized nulls for absent fields draw this per generated file.
    assert!(
        !log.contains("Unsupported value for"),
        "Houdini rejected an emitted field value:\n{log}"
    );
    for var in [
        "HPMT_CONF_SHARED",
        "HPMT_CONF_PRE",
        "HPMT_CONF_SET",
        "HPMT_CONF_SOLO",
        "HPMT_CONF_ONLY",
    ] {
        assert!(
            !log.contains(&format!("var {var} overwritten")),
            "{var} was silently overwritten instead of merged:\n{log}"
        );
    }

    let vars = parse_resolved_vars(&log);
    let resolved = |name: &str| -> Vec<String> {
        vars.get(name)
            .unwrap_or_else(|| panic!("{name} missing from resolved variables:\n{log}"))
            .clone()
    };

    // Before comparing merge order, confirm the package files were loaded at
    // all. If their `enable` clause excludes the Houdini under test, Houdini
    // skips them silently and only the never-gated overrides manifest
    // contributes — every assertion below then fails with a diff that looks
    // like broken merge semantics. `HPMT_CONF_SOLO` is declared by a package
    // and by no override, so it is present exactly when the packages loaded.
    assert!(
        vars.contains_key("HPMT_CONF_SOLO"),
        "package manifests did not load under this Houdini — their `enable` \
         clause probably excludes it. Check `[compat].houdini` on the \
         fixtures against the Houdini being tested.\n{log}"
    );

    // append override: package values in file order, override once, last.
    assert_eq!(
        resolved("HPMT_CONF_SHARED"),
        ["alpha-shared", "zulu-shared", "project-shared"]
    );
    // prepend override: override once, first.
    assert_eq!(resolved("HPMT_CONF_PRE"), ["project-pre", "alpha-pre"]);
    // set override: replaces the package value wholesale.
    assert_eq!(resolved("HPMT_CONF_SET"), ["project-set"]);
    // no override: the package value survives untouched.
    assert_eq!(resolved("HPMT_CONF_SOLO"), ["zulu-solo"]);
    // override of an undeclared var: defined by the overrides manifest.
    assert_eq!(resolved("HPMT_CONF_ONLY"), ["project-only"]);

    // Conditional values: exactly the first matching branch fires — the
    // unconditional fallback is excluded by the compiled negation. The
    // os-gated case also proves compile_os's identifier matches Houdini's
    // houdini_os on this platform.
    assert_eq!(resolved("HPMT_CONF_VERGATE"), ["version-matched"]);
    assert_eq!(resolved("HPMT_CONF_OSGATE"), ["os-matched"]);
    // The broken always-true encoding defined a variable literally named
    // `true`; make sure nothing does that anymore.
    assert!(
        !vars.contains_key("true"),
        "a stray variable named 'true' was defined:\n{log}"
    );
}

/// Regression for the OCIO crash on H22.0.367: `method = "set"` on a
/// path-registered variable must OVERWRITE Houdini's own seed, not append
/// onto it.
///
/// Houdini seeds path-registered variables (OCIO, PYTHONPATH,
/// `HOUDINI_*_PATH`) from its own `$HFS/packages/*.json` — for OCIO, via
/// `"${OCIO-$HFS/...}"` — and then treats them as always-merge-able. hpm's
/// pre-fix list-form `replace` for `set` therefore *appended* onto that
/// seed, so OCIO resolved to `builtin;project` and
/// `OCIO.Config.CreateFromFile` failed to read the two-path value — the
/// reported Main Preferences crash. hpm now emits `set` as a bare flat
/// string, which overwrites the seed.
///
/// This drives the real reproduction rather than a fabricated seed:
/// `$HFS/packages` always loads *in addition to* `HOUDINI_PACKAGE_DIR`,
/// and the project's `~hpm-project-overrides.json` is processed after it
/// (the `builtin;project` order the report observed). A baseline run first
/// confirms the running Houdini actually seeds OCIO; builds that don't
/// (nothing to overwrite) skip the discriminating assertions with a note,
/// since OCIO seeding is a Houdini-version capability, not a missing
/// install.
#[test]
fn houdini_set_overwrites_path_registered_ocio_seed() {
    let Some(hfs) = find_hfs() else {
        assert!(
            std::env::var("HPM_REQUIRE_HOUDINI").is_err(),
            "HPM_REQUIRE_HOUDINI is set but no Houdini installation was found"
        );
        eprintln!(
            "SKIPPED houdini OCIO conformance test: no Houdini installation \
             found (set HFS to enable it)"
        );
        return;
    };

    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let pm = ProjectManager::new(project_root, storage_manager, config).unwrap();
    std::fs::create_dir_all(&pm.project_paths.packages_dir).unwrap();

    // Resolve OCIO through hconfig against the current packages-dir
    // contents. `$HFS/packages/ocio.json` loads additively, so its seed is
    // always in play; our project override (if any) merges after it.
    let resolve_ocio = || -> Option<Vec<String>> {
        let output = hconfig_command(&hfs, &pm.project_paths.packages_dir, temp_dir.path())
            .output()
            .expect("failed to spawn hconfig");
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(
            log.contains("Resolved variables:"),
            "hconfig produced no package log; output:\n{log}"
        );
        assert!(
            !log.contains("Unsupported method value"),
            "Houdini rejected an emitted method:\n{log}"
        );
        parse_resolved_vars(&log).get("OCIO").cloned()
    };

    // Baseline: no project OCIO entry — OCIO is whatever Houdini seeds.
    pm.write_project_overrides_manifest(&IndexMap::new())
        .unwrap();
    let Some(seed) = resolve_ocio().filter(|elements| !elements.is_empty()) else {
        eprintln!(
            "SKIPPED OCIO overwrite assertion: this Houdini does not seed OCIO, \
             so there is nothing for `set` to overwrite"
        );
        return;
    };

    // The reported scenario: the project sets OCIO via `set`. A
    // separator-free marker sidesteps any platform path normalization —
    // the test only cares that the seed is gone, not what replaces it.
    let project_ocio = "hpm-conformance-ocio-marker";
    let mut overrides = IndexMap::new();
    overrides.insert(
        "OCIO".to_string(),
        runtime_entry(EnvMethod::Set, project_ocio),
    );
    pm.write_project_overrides_manifest(&overrides).unwrap();

    let resolved = resolve_ocio().expect("OCIO missing after a `set` override");

    // `set` overwrites: OCIO is exactly the project's value, with none of
    // the builtin seed surviving. The pre-fix list-form `replace` would
    // append the seed (`builtin;project`) — the H22.0.367 crash.
    assert_eq!(
        resolved,
        vec![project_ocio.to_string()],
        "`set` did not overwrite the OCIO seed {seed:?}; resolved OCIO: {resolved:?}"
    );
    for seed_element in &seed {
        assert!(
            !resolved.iter().any(|e| e.contains(seed_element.as_str())),
            "OCIO still carries the builtin seed element {seed_element:?}: {resolved:?}"
        );
    }
}

/// Regression: the emitted `enable` clause must actually be *evaluated* by
/// Houdini — both bounds — not silently ignored.
///
/// `[compat].houdini` lowers to a flat `enable` string
/// (`houdini_version >= '21' and houdini_version < '22'`). Houdini also
/// accepts an *object* form, but with conditional-map semantics rather than
/// conjunction: every key whose expression matches contributes its boolean,
/// and when no key matches Houdini logs `Unsupported value for enable` and
/// leaves the package **enabled**. Re-encoding a range as one key per
/// conjunct therefore does not gate at all. Re-verified directly on
/// 22.0.368 with `hconfig`, against a two-key object using the full clause
/// text (`{"houdini_version >= '21.0'": true, "houdini_version < '22.0'":
/// true}`) — a stronger result than the 21.0.729 note it replaces, which
/// recorded only the upper bound being dropped:
///
/// - Houdini *above* the range: the `>=` key matches, the package loads,
///   and its `hpath` is appended to `HOUDINI_PATH`. Upper bound gone.
/// - Houdini *below* the range: neither key matches, Houdini warns
///   `Unsupported value for enable`, and the package loads anyway. Lower
///   bound gone too.
/// - A *single-key* object below its bound
///   (`{"houdini_version >= '23.0'": true}`) behaves the same way: the same
///   warning, and the package loads. So there is no safe subset of the
///   object form — the rule is not "avoid multiple keys", it is "never emit
///   an object".
///
/// The equivalent string form was disabled in every case in the same run,
/// against an unconditional control package proving the directory was
/// scanned. So the object form is not a narrower gate, it is no gate —
/// which is why the emitted form stays a string even when a third-party
/// validator would prefer one clause per key, and why `hpm pack --sidefx`
/// refuses a bounded range outright rather than reshaping it.
///
/// This test is version-agnostic: it pins that an in-range package loads, an
/// out-of-range-below package does not (lower bound honored), and an
/// out-of-range-above package does not (upper bound honored). If the emitted
/// form ever stops being one Houdini evaluates, `enable` is ignored, the
/// excluded fixtures load, and the assertions fail.
#[test]
fn houdini_evaluates_both_bounds_of_the_emitted_enable() {
    let Some(hfs) = find_hfs() else {
        assert!(
            std::env::var("HPM_REQUIRE_HOUDINI").is_err(),
            "HPM_REQUIRE_HOUDINI is set but no Houdini installation was found"
        );
        eprintln!(
            "SKIPPED houdini enable conformance test: no Houdini installation \
             found (set HFS to enable it)"
        );
        return;
    };

    let temp_dir = TempDir::new().unwrap();
    let (config, storage_manager) = test_setup(temp_dir.path());
    let project_root = temp_dir.path().join("project");
    std::fs::create_dir_all(&project_root).unwrap();
    let pm = ProjectManager::new(project_root, storage_manager, config).unwrap();
    std::fs::create_dir_all(&pm.project_paths.packages_dir).unwrap();

    // (slug, range, var, must_load). The ranges are chosen so the verdict is
    // the same on every Houdini this test can encounter: no release is below
    // 20, none is in [1, 2), and none is at or above 99.
    let fixtures = [
        ("gate-wide", ">=20", "HPMT_GATE_WIDE", true),
        ("gate-future", ">=99", "HPMT_GATE_FUTURE", false),
        // Multi-clause: pins that the *upper* bound is honored — the bound an
        // object-form re-encoding would drop.
        ("gate-past", ">=1, <2", "HPMT_GATE_PAST", false),
    ];

    for (slug, range, var, _) in fixtures {
        let mut manifest = PackageManifest::new(
            PackagePath::new(format!("studio/{slug}")).unwrap(),
            slug.to_string(),
            "1.0.0".to_string(),
            None,
            Vec::new(),
            None,
        );
        manifest.compat.houdini = Some(
            hpm_package::HoudiniRange::parse(range).expect("conformance range is well-formed"),
        );
        let mut runtime = IndexMap::new();
        runtime.insert(var.to_string(), runtime_entry(EnvMethod::Append, "loaded"));
        manifest.runtime = runtime;

        let install_path = temp_dir.path().join(format!("{slug}@1.0.0"));
        std::fs::create_dir_all(&install_path).unwrap();
        let installed = InstalledPackage {
            version: "1.0.0".to_string(),
            manifest,
            install_path,
            is_dev: false,
        };
        pm.generate_houdini_manifest_with_python(&installed, None, &IndexMap::new())
            .unwrap();
    }
    pm.write_project_overrides_manifest(&IndexMap::new())
        .unwrap();

    let output = hconfig_command(&hfs, &pm.project_paths.packages_dir, temp_dir.path())
        .output()
        .expect("failed to spawn hconfig");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        log.contains("Resolved variables:"),
        "hconfig produced no package log; output:\n{log}"
    );

    // Houdini logs this when it cannot make sense of an `enable` value — and
    // then leaves the package enabled. Emitting a form that draws it would
    // turn every version gate into a no-op.
    assert!(
        !log.contains("Unsupported value for enable"),
        "Houdini could not evaluate an emitted `enable` value, so the gate \
         defaulted to enabled:\n{log}"
    );

    let vars = parse_resolved_vars(&log);
    for (slug, range, var, must_load) in fixtures {
        assert_eq!(
            vars.contains_key(var),
            must_load,
            "package {slug} (`[compat].houdini = \"{range}\"`) was {} by this \
             Houdini; its `enable` clause was not evaluated as expected:\n{log}",
            if must_load { "excluded" } else { "loaded" }
        );
    }
}

/// Regression: a package extracted **by hand** into a Houdini packages
/// directory must load even when its hpm dependencies are not installed.
///
/// The `{slug}.json` bundled in a packed archive exists for the no-HPM path
/// — download one archive, unzip it into a packages directory, done. Houdini
/// treats `requires` as a hard gate: a listed package that is not present
/// makes it log `Package <dep> is required by <slug> but is either missing,
/// disabled or invalid` followed by `Package <slug> will be disabled`, and
/// the package contributes nothing. Nothing in that path can satisfy the
/// entry — there is no resolver, and each dependency is a separate download.
/// Dependencies are therefore emitted as `recommends`, which warns by name
/// and still loads.
///
/// This drives the real generator output through a real Houdini, in the
/// hpackage layout a manual extraction produces (`{slug}.json` at the top of
/// the packages directory, content in a `{slug}/` folder beside it).
#[test]
fn houdini_loads_manually_extracted_package_with_missing_dependency() {
    let Some(hfs) = find_hfs() else {
        assert!(
            std::env::var("HPM_REQUIRE_HOUDINI").is_err(),
            "HPM_REQUIRE_HOUDINI is set but no Houdini installation was found"
        );
        eprintln!(
            "SKIPPED houdini manual-install conformance test: no Houdini \
             installation found (set HFS to enable it)"
        );
        return;
    };

    let temp_dir = TempDir::new().unwrap();
    let packages_dir = temp_dir.path().join("packages");
    std::fs::create_dir_all(&packages_dir).unwrap();

    let mut manifest = PackageManifest::new(
        PackagePath::new("studio/manual-tool").unwrap(),
        "manual-tool".to_string(),
        "1.0.0".to_string(),
        None,
        Vec::new(),
        None,
    );
    manifest.compat.houdini =
        Some(hpm_package::HoudiniRange::parse(">=20").expect("conformance range is well-formed"));
    // The dependency deliberately has no counterpart on disk — this is the
    // whole point of the test.
    manifest.dependencies.insert(
        "studio/absent-dep".to_string(),
        hpm_package::DependencySpec::registry("1.0.0", None),
    );
    let mut runtime = IndexMap::new();
    runtime.insert(
        "HPMT_MANUAL_MARKER".to_string(),
        runtime_entry(EnvMethod::Append, "loaded"),
    );
    manifest.runtime = runtime;

    // Exactly what `hpm pack` bundles, laid out the way unzipping into a
    // packages directory lays it out.
    let (filename, native) = manifest.generate_houdini_native_package().unwrap();
    std::fs::create_dir_all(packages_dir.join("manual-tool")).unwrap();
    std::fs::write(
        packages_dir.join(&filename),
        serde_json::to_vec_pretty(&native).unwrap(),
    )
    .unwrap();

    let output = hconfig_command(&hfs, &packages_dir, temp_dir.path())
        .output()
        .expect("failed to spawn hconfig");
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        log.contains("Resolved variables:"),
        "hconfig produced no package log; output:\n{log}"
    );

    assert!(
        !log.lines()
            .any(|line| line.contains("manual-tool") && line.contains("will be disabled")),
        "Houdini disabled a manually-extracted package because a dependency \
         was absent — dependencies must not be emitted as hard `requires`:\n{log}"
    );

    let vars = parse_resolved_vars(&log);
    assert!(
        vars.contains_key("HPMT_MANUAL_MARKER"),
        "the manually-extracted package contributed nothing:\n{log}"
    );
    // Compare with separators normalised: Houdini reports paths with forward
    // slashes on every platform (`C:/Users/.../packages/manual-tool`), while
    // `Path::display` uses the native separator, so a raw comparison fails on
    // Windows only.
    let slash = |s: &str| s.replace('\\', "/");
    assert_eq!(
        vars.get("PKG_MANUAL_TOOL")
            .map(|v| v.iter().map(|e| slash(e)).collect::<Vec<_>>()),
        Some(vec![slash(
            &packages_dir.join("manual-tool").display().to_string()
        )]),
        "the package root did not resolve to the extracted content folder:\n{log}"
    );
}
