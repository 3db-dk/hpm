use super::*;
use base64::Engine;
use std::fs;
use tempfile::TempDir;

fn create_test_package(dir: &Path) {
    fs::write(
        dir.join("hpm.toml"),
        r#"[package]
path = "studio/test-pkg"
name = "Test Package"
version = "1.0.0"
"#,
    )
    .unwrap();
    fs::write(dir.join("README.md"), "# Test").unwrap();
    fs::create_dir_all(dir.join("otls")).unwrap();
    fs::write(dir.join("otls/tool.hda"), b"hda-content").unwrap();
}

#[test]
fn ignore_rules_exclude_git_and_hpm() {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join(".git")).unwrap();
    fs::create_dir_all(dir.path().join(".hpm")).unwrap();

    let rules = build_ignore_rules(dir.path()).unwrap();

    assert!(
        rules
            .matched_path_or_any_parents(Path::new(".git/config"), false)
            .is_ignore()
    );
    assert!(
        rules
            .matched_path_or_any_parents(Path::new(".hpm/config.toml"), false)
            .is_ignore()
    );
    assert!(
        !rules
            .matched_path_or_any_parents(Path::new("hpm.toml"), false)
            .is_ignore()
    );
}

#[test]
fn ignore_rules_load_gitignore_and_hpmignore() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join(".gitignore"), "*.log\n").unwrap();
    fs::write(dir.path().join(".hpmignore"), "build/\n").unwrap();

    let rules = build_ignore_rules(dir.path()).unwrap();

    assert!(
        rules
            .matched_path_or_any_parents(Path::new("debug.log"), false)
            .is_ignore()
    );
    assert!(
        rules
            .matched_path_or_any_parents(Path::new("build/out.o"), false)
            .is_ignore()
    );
    assert!(
        !rules
            .matched_path_or_any_parents(Path::new("src/main.rs"), false)
            .is_ignore()
    );
}

#[test]
fn archive_contains_expected_files() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    // Add dirs that should be excluded
    fs::create_dir_all(dir.path().join(".git/objects")).unwrap();
    fs::write(dir.path().join(".git/config"), "gitconfig").unwrap();
    fs::create_dir_all(dir.path().join(".hpm")).unwrap();
    fs::write(dir.path().join(".hpm/config.toml"), "").unwrap();

    let output_dir = TempDir::new().unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    let archive_path = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();

    assert!(archive_path.exists());
    assert_eq!(archive_path.file_name().unwrap(), "test-pkg-1.0.0.zip");

    // Verify contents
    let file = fs::File::open(&archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    assert!(names.contains(&"hpm.toml".to_string()));
    assert!(names.contains(&"README.md".to_string()));
    assert!(names.contains(&"otls/tool.hda".to_string()));
    assert!(!names.iter().any(|n| n.starts_with(".git")));
    assert!(!names.iter().any(|n| n.starts_with(".hpm")));
}

/// Regression: every entry was written with `SimpleFileOptions::default()`,
/// which records 0o644 unconditionally. A package shipping a `[scripts]`
/// program (e.g. TumblePipe's `bin/macos-aarch64/tt_setup`) therefore
/// installed non-executable on every Unix host and failed at spawn with
/// `Permission denied (os error 13)`, while the Windows archive worked because
/// executability there isn't a file mode.
#[cfg(unix)]
#[test]
fn archive_preserves_executable_bit() {
    use std::os::unix::fs::PermissionsExt;

    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("bin")).unwrap();
    let tool = dir.path().join("bin/tt_setup");
    fs::write(&tool, b"binary").unwrap();
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755)).unwrap();

    let output_dir = TempDir::new().unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    let archive_path = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();

    let file = fs::File::open(&archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let mode_of = |zip: &mut zip::ZipArchive<fs::File>, name: &str| {
        zip.by_name(name).unwrap().unix_mode().unwrap() & 0o777
    };

    assert_eq!(mode_of(&mut zip, "bin/tt_setup"), 0o755);
    // Ordinary content stays non-executable.
    assert_eq!(mode_of(&mut zip, "hpm.toml"), 0o644);
    assert_eq!(mode_of(&mut zip, "otls/tool.hda"), 0o644);
}

/// Regression: `entry.file_type()` describes the link, not its target, so
/// testing it alone dropped every symlink from the archive without a word. A
/// package laying out `libfoo.so -> libfoo.so.1.2.3` — the normal Unix
/// convention — shipped without `libfoo.so`. The link is now packed as an
/// ordinary file holding the target's bytes.
#[cfg(unix)]
#[test]
fn archive_packs_symlinked_files_as_their_contents() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("lib")).unwrap();
    fs::write(dir.path().join("lib/libfoo.so.1"), b"real-bytes").unwrap();
    std::os::unix::fs::symlink("libfoo.so.1", dir.path().join("lib/libfoo.so")).unwrap();
    // A broken link must not fail the pack.
    std::os::unix::fs::symlink("nowhere.so", dir.path().join("lib/libdead.so")).unwrap();

    let output_dir = TempDir::new().unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    let archive_path = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();

    let file = fs::File::open(&archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    assert!(names.contains(&"lib/libfoo.so".to_string()), "{names:?}");
    assert!(names.contains(&"lib/libfoo.so.1".to_string()), "{names:?}");
    assert!(
        !names.contains(&"lib/libdead.so".to_string()),
        "a broken link has nothing to pack: {names:?}"
    );

    // The entry carries the target's bytes, not the target's *path*, so the
    // archive stays symlink-free and extraction needs no link support.
    let mut entry = zip.by_name("lib/libfoo.so").unwrap();
    let mut got = Vec::new();
    std::io::Read::read_to_end(&mut entry, &mut got).unwrap();
    assert_eq!(got, b"real-bytes");
}

/// The mode is normalised to 0o755/0o644 rather than forwarded verbatim, so
/// two machines with different umasks pack an identical tree to identical
/// bytes. Without this the package checksum would depend on the packing user.
#[cfg(unix)]
#[test]
fn archive_mode_ignores_umask_dependent_bits() {
    use std::os::unix::fs::PermissionsExt;

    let build = |group_writable: bool| {
        let dir = TempDir::new().unwrap();
        create_test_package(dir.path());
        fs::set_permissions(
            dir.path().join("hpm.toml"),
            fs::Permissions::from_mode(if group_writable { 0o664 } else { 0o644 }),
        )
        .unwrap();
        let output_dir = TempDir::new().unwrap();
        let ignore = build_ignore_rules(dir.path()).unwrap();
        let archive_path = create_archive(
            dir.path(),
            "test-pkg",
            "1.0.0",
            output_dir.path(),
            &ignore,
            None,
            None,
            ArchiveLayout::default(),
        )
        .unwrap();
        fs::read(&archive_path).unwrap()
    };

    assert_eq!(build(false), build(true));
}

#[test]
fn checksum_is_deterministic() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let out1 = TempDir::new().unwrap();
    let out2 = TempDir::new().unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();

    let path1 = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        out1.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();
    let path2 = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        out2.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();

    let cksum1 = compute_archive_checksum(&path1).unwrap();
    let cksum2 = compute_archive_checksum(&path2).unwrap();

    assert_eq!(cksum1, cksum2);
    assert_eq!(cksum1.len(), 64); // SHA-256 hex is 64 chars
}

#[test]
fn sign_and_verify_roundtrip() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    let archive_path = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        &ignore,
        None,
        None,
        ArchiveLayout::default(),
    )
    .unwrap();

    // Generate a keypair for testing
    let secret = [42u8; 32];
    let signing_key = SigningKey::from_bytes(&secret);

    let (sig_b64, key_id) = sign_archive(&archive_path, &signing_key).unwrap();

    // Verify signature
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(&sig_b64)
        .unwrap();
    let signature = ed25519_dalek::Signature::from_bytes(sig_bytes.as_slice().try_into().unwrap());

    let archive_bytes = fs::read(&archive_path).unwrap();
    let verifying_key = signing_key.verifying_key();
    assert!(ed25519_dalek::Verifier::verify(&verifying_key, &archive_bytes, &signature).is_ok());

    // key_id is first 8 bytes of public key in hex = 16 chars
    assert_eq!(key_id.len(), 16);
}

#[test]
fn invalid_key_file_not_pem() {
    let dir = TempDir::new().unwrap();
    let key_path = dir.path().join("bad.pem");
    fs::write(&key_path, b"garbage").unwrap();

    let result = load_signing_key(&key_path);
    assert!(result.is_err());
    assert!(matches!(result.unwrap_err(), PackError::SigningKey(_)));
}

#[test]
fn invalid_key_file_not_found() {
    let result = load_signing_key(Path::new("/nonexistent/key.bin"));
    assert!(result.is_err());
    assert!(matches!(result.unwrap_err(), PackError::SigningKey(_)));
}

#[test]
fn load_signing_key_pem_roundtrip() {
    use ed25519_dalek::pkcs8::EncodePrivateKey;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;

    let original = SigningKey::from_bytes(&[7u8; 32]);
    let pem = original.to_pkcs8_pem(LineEnding::LF).unwrap();

    let dir = TempDir::new().unwrap();
    let key_path = dir.path().join("signing.pem");
    fs::write(&key_path, pem.as_bytes()).unwrap();

    let loaded = load_signing_key(&key_path).unwrap();
    assert_eq!(
        loaded.verifying_key().to_bytes(),
        original.verifying_key().to_bytes()
    );
}

#[test]
fn load_signing_key_from_pem_inline() {
    use ed25519_dalek::pkcs8::EncodePrivateKey;
    use ed25519_dalek::pkcs8::spki::der::pem::LineEnding;

    let original = SigningKey::from_bytes(&[9u8; 32]);
    let pem = original.to_pkcs8_pem(LineEnding::LF).unwrap();

    let loaded = load_signing_key_from_pem(&pem).unwrap();
    assert_eq!(
        loaded.verifying_key().to_bytes(),
        original.verifying_key().to_bytes()
    );
}

#[test]
fn pack_without_signing() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        None,
        &StageConfig::default(),
        ArchiveLayout::default(),
    )
    .unwrap();

    assert!(result.archive_path.exists());
    assert!(!result.checksum.is_empty());
    assert!(result.signature.is_none());
    assert!(result.key_id.is_none());
}

#[test]
fn pack_with_signing() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let secret = [7u8; 32];
    let signing_key = SigningKey::from_bytes(&secret);

    let output_dir = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        Some(&signing_key),
        None,
        &StageConfig::default(),
        ArchiveLayout::default(),
    )
    .unwrap();

    assert!(result.archive_path.exists());
    assert!(!result.checksum.is_empty());
    assert!(result.signature.is_some());
    assert!(result.key_id.is_some());
}

fn create_native_test_package(dir: &Path) {
    create_test_package(dir);
    fs::create_dir_all(dir.join("lib/linux-x86_64")).unwrap();
    fs::write(dir.join("lib/linux-x86_64/libfoo.so"), b"elf-binary").unwrap();
    fs::create_dir_all(dir.join("lib/macos-aarch64")).unwrap();
    fs::write(dir.join("lib/macos-aarch64/libfoo.dylib"), b"macho-binary").unwrap();
    fs::create_dir_all(dir.join("lib/windows-x86_64")).unwrap();
    fs::write(dir.join("lib/windows-x86_64/foo.dll"), b"pe-binary").unwrap();
}

fn test_stage_config() -> hpm_package::manifest::StageConfig {
    use hpm_package::manifest::{PlaceRule, PlatformStaging, StageConfig, StagePlatformRules};
    let mut entries = indexmap::IndexMap::new();
    for plat in ["linux-x86_64", "macos-aarch64", "windows-x86_64"] {
        entries.insert(
            plat.parse::<hpm_package::Platform>().unwrap(),
            StagePlatformRules {
                place: vec![PlaceRule {
                    from: format!("lib/{}/*", plat),
                    to: format!("lib/{}/", plat),
                }],
            },
        );
    }
    StageConfig {
        platform: PlatformStaging { entries },
        ..Default::default()
    }
}

#[test]
fn platform_archive_name_includes_platform() {
    let dir = TempDir::new().unwrap();
    create_native_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let stage_config = test_stage_config();
    let platform = hpm_package::platform::Platform::LinuxX86_64;

    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        Some(&platform),
        &stage_config,
        ArchiveLayout::default(),
    )
    .unwrap();

    assert_eq!(
        result.archive_path.file_name().unwrap(),
        "test-pkg-1.0.0-linux-x86_64.zip"
    );
    assert_eq!(result.platform, Some(Platform::LinuxX86_64));
}

#[test]
fn platform_archive_excludes_other_platforms() {
    let dir = TempDir::new().unwrap();
    create_native_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let stage_config = test_stage_config();
    let platform = hpm_package::platform::Platform::LinuxX86_64;

    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        Some(&platform),
        &stage_config,
        ArchiveLayout::default(),
    )
    .unwrap();

    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    // Should contain linux files
    assert!(names.contains(&"lib/linux-x86_64/libfoo.so".to_string()));
    // Should NOT contain other platforms
    assert!(!names.iter().any(|n| n.contains("macos-aarch64")));
    assert!(!names.iter().any(|n| n.contains("windows-x86_64")));
    // Should still contain shared files
    assert!(names.contains(&"hpm.toml".to_string()));
    assert!(names.contains(&"README.md".to_string()));
}

#[test]
fn shared_glob_across_platforms_rides_through_each_archive() {
    // A glob listed identically under every platform declares common
    // content with a shared install path; the matched files must
    // appear in every per-platform archive.
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("resolver/houdini21")).unwrap();
    fs::write(
        dir.path().join("resolver/houdini21/foo.dll"),
        b"shared-binary",
    )
    .unwrap();

    // The same `from` glob listed under every platform declares
    // common content with a shared install path — the place rule's
    // `to = "resolver/"` plus the basename-only rewrite keeps the
    // file at its original layout in every per-platform archive.
    let mut entries = indexmap::IndexMap::new();
    for plat in ["linux-x86_64", "macos-aarch64", "windows-x86_64"] {
        entries.insert(
            plat.parse::<hpm_package::Platform>().unwrap(),
            hpm_package::manifest::StagePlatformRules {
                place: vec![hpm_package::manifest::PlaceRule {
                    from: "resolver/houdini*/**/*".to_string(),
                    to: "resolver/houdini21/".to_string(),
                }],
            },
        );
    }
    let stage_config = hpm_package::manifest::StageConfig {
        platform: hpm_package::manifest::PlatformStaging { entries },
        ..Default::default()
    };

    for platform in [
        hpm_package::platform::Platform::LinuxX86_64,
        hpm_package::platform::Platform::MacosAarch64,
        hpm_package::platform::Platform::WindowsX86_64,
    ] {
        let output_dir = TempDir::new().unwrap();
        let result = pack(
            dir.path(),
            "test-pkg",
            "1.0.0",
            output_dir.path(),
            None,
            Some(&platform),
            &stage_config,
            ArchiveLayout::default(),
        )
        .unwrap();

        let file = fs::File::open(&result.archive_path).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..zip.len())
            .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
            .collect();

        assert!(
            names.contains(&"resolver/houdini21/foo.dll".to_string()),
            "shared resolver binary missing from {} archive: {:?}",
            platform,
            names
        );
    }
}

#[test]
fn target_glob_overrides_other_platform_match() {
    // A path claimed by the target wins over an exclude from another
    // platform's glob.
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("shared")).unwrap();
    fs::write(dir.path().join("shared/binary.so"), b"data").unwrap();

    // Linux claims `shared/*`; macOS claims `shared/*` AND
    // `lib/macos-aarch64/*`. When packing for Linux, `shared/binary.so`
    // matches the target's rule (kept), and we also confirm the file
    // isn't dropped just because macOS also lists `shared/*`.
    let mut entries = indexmap::IndexMap::new();
    entries.insert(
        hpm_package::Platform::LinuxX86_64,
        hpm_package::manifest::StagePlatformRules {
            place: vec![hpm_package::manifest::PlaceRule {
                from: "shared/*".to_string(),
                to: "shared/".to_string(),
            }],
        },
    );
    entries.insert(
        hpm_package::Platform::MacosAarch64,
        hpm_package::manifest::StagePlatformRules {
            place: vec![
                hpm_package::manifest::PlaceRule {
                    from: "shared/*".to_string(),
                    to: "shared/".to_string(),
                },
                hpm_package::manifest::PlaceRule {
                    from: "lib/macos-aarch64/*".to_string(),
                    to: "lib/macos-aarch64/".to_string(),
                },
            ],
        },
    );
    let stage_config = hpm_package::manifest::StageConfig {
        platform: hpm_package::manifest::PlatformStaging { entries },
        ..Default::default()
    };

    let output_dir = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        Some(&hpm_package::platform::Platform::LinuxX86_64),
        &stage_config,
        ArchiveLayout::default(),
    )
    .unwrap();

    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    assert!(names.contains(&"shared/binary.so".to_string()));
}

#[test]
fn pack_without_platform_has_no_platform_tag() {
    let dir = TempDir::new().unwrap();
    create_native_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        None,
        &StageConfig::default(),
        ArchiveLayout::default(),
    )
    .unwrap();

    assert_eq!(
        result.archive_path.file_name().unwrap(),
        "test-pkg-1.0.0.zip"
    );
    assert!(result.platform.is_none());
}

#[test]
fn inject_files_added_to_archive() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let inject = vec![(
        "test-pkg.json".to_string(),
        b"{\"name\": \"test-pkg\"}".to_vec(),
    )];

    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        None,
        &StageConfig::default(),
        ArchiveLayout {
            inject_files: &inject,
            content_prefix: None,
        },
    )
    .unwrap();

    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    assert!(names.contains(&"test-pkg.json".to_string()));
    assert!(names.contains(&"hpm.toml".to_string()));

    // Verify injected file content
    let mut injected = zip.by_name("test-pkg.json").unwrap();
    let mut content = String::new();
    std::io::Read::read_to_string(&mut injected, &mut content).unwrap();
    assert_eq!(content, "{\"name\": \"test-pkg\"}");
}

#[test]
fn content_prefix_produces_hpackage_layout() {
    // With a content prefix (the package slug), staged content lands under
    // `{slug}/` while injected files (the generated `{slug}.json`) stay at
    // the archive root — the layout Houdini's package system expects when
    // the archive is extracted straight into a packages directory.
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let output_dir = TempDir::new().unwrap();
    let inject = vec![(
        "test-pkg.json".to_string(),
        b"{\"hpath\": \"$HOUDINI_PACKAGE_PATH/test-pkg\"}".to_vec(),
    )];

    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        None,
        &StageConfig::default(),
        ArchiveLayout {
            inject_files: &inject,
            content_prefix: Some("test-pkg"),
        },
    )
    .unwrap();

    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    // Injected json at the root; all content under the slug folder.
    assert!(names.contains(&"test-pkg.json".to_string()));
    assert!(names.contains(&"test-pkg/hpm.toml".to_string()));
    assert!(names.contains(&"test-pkg/otls/tool.hda".to_string()));
    // Nothing else at the root.
    for name in &names {
        assert!(
            name == "test-pkg.json" || name.starts_with("test-pkg/"),
            "unexpected root-level entry: {name}"
        );
    }
}

#[test]
fn hand_written_json_ships_once_at_root_under_prefix() {
    // A hand-written {slug}.json in the package dir is injected (by content)
    // at the archive root; the staged copy is skipped so it isn't shipped
    // twice (once at the root, once under the content prefix).
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::write(dir.path().join("test-pkg.json"), b"{\"hand\": true}").unwrap();

    let output_dir = TempDir::new().unwrap();
    let inject = vec![("test-pkg.json".to_string(), b"{\"hand\": true}".to_vec())];

    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        output_dir.path(),
        None,
        None,
        &StageConfig::default(),
        ArchiveLayout {
            inject_files: &inject,
            content_prefix: Some("test-pkg"),
        },
    )
    .unwrap();

    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    let names: Vec<String> = (0..zip.len())
        .map(|i| zip.by_index(i).unwrap().name().unwrap().into_owned())
        .collect();

    assert_eq!(
        names.iter().filter(|n| n.contains("test-pkg.json")).count(),
        1,
        "json shipped more than once: {names:?}"
    );
    assert!(names.contains(&"test-pkg.json".to_string()));

    let mut injected = zip.by_name("test-pkg.json").unwrap();
    let mut content = String::new();
    std::io::Read::read_to_string(&mut injected, &mut content).unwrap();
    assert_eq!(content, "{\"hand\": true}");
}

/// A `--output` directory that doesn't exist yet is created rather than
/// failing with a bare `No such file or directory` naming the archive.
/// Release scripts write into `dist/` on a clean checkout.
#[test]
fn missing_output_directory_is_created() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());

    let output_root = TempDir::new().unwrap();
    // Two levels deep, neither of which exists.
    let output_dir = output_root.path().join("dist").join("archives");
    assert!(!output_dir.exists());

    let ignore = build_ignore_rules(dir.path()).unwrap();
    let archive_path = create_archive(
        dir.path(),
        "test-pkg",
        "1.0.0",
        &output_dir,
        &ignore,
        None,
        None,
        super::ArchiveLayout::default(),
    )
    .unwrap();

    assert!(archive_path.exists());
    assert_eq!(archive_path.parent().unwrap(), output_dir);
}

/// Known-answer test for the signing wire format.
///
/// `signature_roundtrip_verifies` signs and verifies with the same build, so
/// it holds even if the bytes on the wire change — which is the one thing a
/// signing dependency must never do. Every `sig`/`kid` already published to a
/// registry was produced by this code path, and the registry verifies them
/// against the same fixed vectors; a bump that silently altered the encoding
/// would invalidate every signature in existence and only show up at install
/// time on a user's machine.
///
/// The expected values below were produced under ed25519-dalek 2.x and must
/// survive every upgrade of it, of `sha2`, and of `base64`. Ed25519 is
/// deterministic (RFC 8032), so there is no nonce to make this flaky: a
/// changed value means the format changed, not that the test is unstable.
#[test]
fn signing_matches_the_published_wire_format() {
    let signing_key = SigningKey::from_bytes(&[42u8; 32]);
    let (sig_b64, key_id) = sign_bytes(b"hpm known-answer test vector", &signing_key);

    assert_eq!(
        sig_b64,
        "a0Mrt4BcAL0ehUR6cfwL2Q7lEKLdzfP1RPH3Gl7GW45OHmubmgwQb7vlHWE5+f0wzeXfpRIG8z6mJSJ/Lf7hCQ=="
    );
    assert_eq!(key_id, "197f6b23e16c8532");
}

mod properties {
    use super::super::prop_support::{file_tree, ignore_file, write_tree};
    use super::*;
    use proptest::prelude::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// The reference walk: visit every file and keep the ones that neither the
    /// file nor any ancestor directory excludes. This is the walk
    /// `collect_stage_entries` did before it learned to prune.
    fn reference_files(root: &Path, ignore: &ignore::gitignore::Gitignore) -> BTreeSet<String> {
        walkdir::WalkDir::new(root)
            .into_iter()
            .map(Result::unwrap)
            .filter(|e| e.file_type().is_file())
            .filter_map(|e| {
                let rel = e.path().strip_prefix(root).unwrap().to_path_buf();
                (!ignore.matched_path_or_any_parents(&rel, false).is_ignore())
                    .then(|| hpm_package::path_util::relative_path_to_forward_slash(&rel))
            })
            .collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        /// Pruning ignored directories during the staging walk must be exact:
        /// the result equals a full walk that checks every file against its
        /// ancestors. The rule pool mixes directory excludes with `!`
        /// re-includes, including ones under an excluded parent (which gitignore
        /// says cannot take effect), so a pruning shortcut that drops a
        /// re-included file, or keeps one it shouldn't, fails here.
        #[test]
        fn prop_pruned_walk_matches_full_walk(
            files in file_tree(),
            gitignore in ignore_file(),
            hpmignore in ignore_file(),
        ) {
            let dir = TempDir::new().unwrap();
            write_tree(dir.path(), &files);
            fs::write(dir.path().join(".gitignore"), &gitignore).unwrap();
            fs::write(dir.path().join(".hpmignore"), &hpmignore).unwrap();
            let ignore = build_ignore_rules(dir.path()).unwrap();

            let walked: BTreeSet<String> = collect_stage_entries(dir.path(), &ignore, None, None)
                .unwrap()
                .entries
                .into_iter()
                .map(|(_, dest)| dest)
                .collect();

            prop_assert_eq!(walked, reference_files(dir.path(), &ignore));
        }

        /// Every staged file gets its own non-empty archive path inside the
        /// image, or the walk refuses with a place-target error naming a
        /// real collision. `hpm pack`, `hpm build` and dev copies all take
        /// this list, so a shared or empty path would otherwise be a zip
        /// error in one, a silently dropped file in another.
        #[test]
        fn prop_staged_archive_paths_are_distinct_names(
            files in file_tree(),
            rules in proptest::collection::vec(
                (
                    proptest::sample::select(PLACE_FROM),
                    proptest::sample::select(PLACE_TO),
                ),
                0..4,
            ),
        ) {
            let dir = TempDir::new().unwrap();
            write_tree(dir.path(), &files);
            let ignore = build_ignore_rules(dir.path()).unwrap();
            let linux = hpm_package::platform::Platform::LinuxX86_64;
            let filter = StageFilter::new(&linux_place(&rules), Some(&linux)).unwrap();

            // What the filter maps each walked file to, before any refusal.
            let mut mapped: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for rel in &files {
                if ignore.matched_path_or_any_parents(rel, false).is_ignore() {
                    continue;
                }
                if let Some(dest) = filter.archive_path_for(rel) {
                    mapped.entry(dest).or_default().push(rel.clone());
                }
            }

            match collect_stage_entries(dir.path(), &ignore, Some(&filter), None) {
                Ok(staged) => {
                    let entries = staged.entries;
                    let mut seen = BTreeSet::new();
                    for (source, dest) in &entries {
                        prop_assert!(!dest.is_empty(), "{:?} staged at the image root itself", source);
                        let confined =
                            hpm_package::path_util::confined_relative_path(Path::new(dest)).unwrap();
                        prop_assert_eq!(
                            &hpm_package::path_util::relative_path_to_forward_slash(&confined),
                            dest
                        );
                        prop_assert!(seen.insert(dest.clone()), "{} staged twice", dest);
                    }
                    prop_assert_eq!(seen.len(), mapped.len());
                }
                Err(PackError::PlaceTarget(message)) => {
                    prop_assert!(
                        mapped.values().any(|sources| sources.len() > 1),
                        "refused without a collision: {}", message
                    );
                }
                Err(e) => prop_assert!(false, "unexpected error: {}", e),
            }
        }
    }

    /// `from` globs over the [`file_tree`] vocabulary: several match the same
    /// files, and some match files with equal names in different directories.
    const PLACE_FROM: &[&str] = &["**/*.so", "build/*", "dso/*", "*.txt", "a/**/f.txt"];
    /// `to` forms: directories (`/`, `.`, `./`, empty, trailing `/.`) keep
    /// each file's name; a literal path gives every match the same name.
    const PLACE_TO: &[&str] = &["", ".", "./", "dso/linux/", "lib/.", "bin/tool", "x/lib.so"];
}

/// The `key_id` (hex of the first 8 public-key bytes) and the signature go
/// into `hpm pack --json` and the registry; pinned for a fixed key and input.
#[test]
fn signing_key_id_and_signature_golden() {
    let key = signing::SigningKey::from_bytes(&[7u8; 32]);
    let (signature, key_id) = signing::sign_bytes(b"archive bytes", &key);
    assert_eq!(key_id, "ea4a6c63e29c520a");
    assert_eq!(
        signature,
        "SqowQmqYEcTqZBcktGIoZWsQ9XngmoHlUopyLYUCi7pb5dqFrRereRSjQvT7n5969/ctERqcoJVvtD4tgHvkCw=="
    );
}

#[test]
fn compute_archive_checksum_meets_the_digest_spec() {
    crate::digest_spec::check_file_hasher(|p| compute_archive_checksum(p).unwrap());
    assert_eq!(
        compute_bytes_checksum(b"abc"),
        crate::digest_spec::reference_hex(b"abc")
    );
}

/// A stage config placing `from` -> `to` on Linux.
fn linux_place(rules: &[(&str, &str)]) -> hpm_package::manifest::StageConfig {
    let mut entries = indexmap::IndexMap::new();
    entries.insert(
        hpm_package::platform::Platform::LinuxX86_64,
        hpm_package::manifest::StagePlatformRules {
            place: rules
                .iter()
                .map(|(from, to)| hpm_package::manifest::PlaceRule {
                    from: from.to_string(),
                    to: to.to_string(),
                })
                .collect(),
        },
    );
    hpm_package::manifest::StageConfig {
        platform: hpm_package::manifest::PlatformStaging { entries },
        ..Default::default()
    }
}

/// The `to` forms package authors use keep placing files where they say:
/// a directory, the archive root as `./` or `.`, a literal file path, and
/// nested directories.
#[test]
fn place_rule_targets_that_must_keep_working() {
    let linux = hpm_package::platform::Platform::LinuxX86_64;
    for (to, rel, expected) in [
        (
            "dso/linux-x86_64/",
            "build/libfoo.so",
            "dso/linux-x86_64/libfoo.so",
        ),
        ("./", "build/libfoo.so", "libfoo.so"),
        (".", "build/libfoo.so", "libfoo.so"),
        ("", "build/libfoo.so", "libfoo.so"),
        ("lib/.", "build/libfoo.so", "lib/libfoo.so"),
        ("bin/tool", "build/tool-linux", "bin/tool"),
        ("a/b/c.so", "build/x.so", "a/b/c.so"),
        ("lib..d/", "build/x.so", "lib..d/x.so"),
    ] {
        let filter = StageFilter::new(&linux_place(&[("build/*", to)]), Some(&linux)).unwrap();
        assert_eq!(
            filter.archive_path_for(rel).as_deref(),
            Some(expected),
            "to = {to:?}"
        );
    }
}

/// `hpm build` materialises those placements inside the output directory.
#[test]
fn stage_to_dir_places_files_inside_the_output() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("build")).unwrap();
    fs::write(dir.path().join("build/libfoo.so"), b"so").unwrap();
    let out = TempDir::new().unwrap();
    let linux = hpm_package::platform::Platform::LinuxX86_64;
    let filter = StageFilter::new(
        &linux_place(&[("build/*", "dso/linux-x86_64/")]),
        Some(&linux),
    )
    .unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    stage_to_dir(dir.path(), out.path(), &ignore, Some(&filter)).unwrap();
    assert!(out.path().join("dso/linux-x86_64/libfoo.so").is_file());
}

/// Place-rule targets that leave the install image are refused, so neither
/// `hpm build` nor `hpm pack` can put a file outside it.
#[test]
fn place_rule_targets_cannot_leave_the_image() {
    let linux = hpm_package::platform::Platform::LinuxX86_64;
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("build")).unwrap();
    fs::write(dir.path().join("build/libfoo.so"), b"so").unwrap();
    let outside = TempDir::new().unwrap();
    let escaped = outside.path().join("escaped.so");
    let abs = escaped.to_str().unwrap().replace('\\', "/");
    let climb = "../escaped-climb.so".to_string();

    for to in [
        abs.as_str(),
        climb.as_str(),
        "../../x",
        "a/../../x",
        "..\\x",
        "C:\\x",
        "C:x",
        "a:b",
    ] {
        let stage = linux_place(&[("build/*", to)]);
        // `hpm build`: staging into an output dir.
        let out = outside.path().join("dist");
        let staged = StageFilter::new(&stage, Some(&linux)).and_then(|filter| {
            let ignore = build_ignore_rules(dir.path())?;
            stage_to_dir(dir.path(), &out, &ignore, Some(&filter))
        });
        assert!(staged.is_err(), "hpm build accepted to = {to:?}");
        assert!(!escaped.exists(), "{to:?}: staged outside the output");
        assert!(!outside.path().join("escaped-climb.so").exists());

        // `hpm pack`: the archive must not carry an escaping entry name.
        let pack_out = TempDir::new().unwrap();
        let packed = pack(
            dir.path(),
            "test-pkg",
            "1.0.0",
            pack_out.path(),
            None,
            Some(&linux),
            &stage,
            ArchiveLayout::default(),
        );
        assert!(packed.is_err(), "hpm pack accepted to = {to:?}");
    }
}

/// Files that merely mention keys, and public keys, are ordinary content.
#[test]
fn public_keys_and_docs_about_keys_pack() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::write(
        dir.path().join("SIGNING.md"),
        format!(
            "Generate a key with openssl; it starts with {}.\n",
            pem_line("BEGIN", "")
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("release.pub"),
        "-----BEGIN PUBLIC KEY-----\nMCowBQYDK2VwAyEA\n-----END PUBLIC KEY-----\n",
    )
    .unwrap();
    let out = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        out.path(),
        None,
        None,
        &hpm_package::manifest::StageConfig::default(),
        ArchiveLayout::default(),
    )
    .unwrap();
    let file = fs::File::open(&result.archive_path).unwrap();
    let mut zip = zip::ZipArchive::new(file).unwrap();
    assert!(zip.by_name("SIGNING.md").is_ok());
    assert!(zip.by_name("release.pub").is_ok());
}

/// A link in the package tree that points outside it is refused: packing
/// it would ship whatever it points at (a home directory's keys, a CI
/// environment).
#[cfg(unix)]
#[test]
fn links_out_of_the_package_tree_are_refused() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("id_ed25519"), b"secret material").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("id_ed25519"),
        dir.path().join("notes.txt"),
    )
    .unwrap();
    std::os::unix::fs::symlink(
        "../../../../../../../../etc/hosts",
        dir.path().join("hosts"),
    )
    .unwrap();
    let out = TempDir::new().unwrap();
    let result = pack(
        dir.path(),
        "test-pkg",
        "1.0.0",
        out.path(),
        None,
        None,
        &hpm_package::manifest::StageConfig::default(),
        ArchiveLayout::default(),
    );
    assert!(result.is_err(), "packed a link out of the package tree");
}

/// A private key in the package tree, however it got there, is never
/// packed.
#[test]
fn private_keys_are_never_packed() {
    for kind in ["", "OPENSSH ", "RSA ", "ENCRYPTED "] {
        let pem = format!(
            "{}\nnot-a-real-key\n{}\n",
            pem_line("BEGIN", kind),
            pem_line("END", kind)
        );
        let dir = TempDir::new().unwrap();
        create_test_package(dir.path());
        fs::write(dir.path().join("signing.pem"), pem).unwrap();
        let out = TempDir::new().unwrap();
        let result = pack(
            dir.path(),
            "test-pkg",
            "1.0.0",
            out.path(),
            None,
            None,
            &hpm_package::manifest::StageConfig::default(),
            ArchiveLayout::default(),
        );
        assert!(result.is_err(), "packed a private key: {kind:?}");
    }
}

/// A fake PEM armor line for `<kind>PRIVATE KEY`, assembled at run time so
/// the test source holds no key-shaped literal for secret scanners to flag.
fn pem_line(edge: &str, kind: &str) -> String {
    format!("-----{edge} {kind}{} KEY-----", "PRIVATE")
}

/// Create a linked directory (symlink on Unix, NTFS junction on Windows —
/// works without Developer Mode or admin rights).
fn link_dir(target: &Path, link: &Path) {
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    junction::create(target, link).unwrap();
}

/// A non-ignored linked folder (symlink or Windows junction) is left out of
/// staging and surfaced in `skipped_links` across `collect_stage_entries`,
/// `stage_to_dir_report`, and `pack_package` (without duplicating warnings
/// when `--solid` is also enabled). Linked folders excluded by `.gitignore`
/// (including trailing-slash directory rules) or `[stage].exclude` stay quiet,
/// while file-level `[stage].include` / `place` rules never hide a linked
/// folder warning.
#[test]
fn linked_folders_are_reported_when_not_ignored_and_quiet_when_ignored() {
    let external = TempDir::new().unwrap();
    fs::write(external.path().join("plugin.dll"), b"dll-bytes").unwrap();

    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("hpm.toml"),
        r#"[package]
path = "studio/test-pkg"
name = "Test Package"
version = "1.0.0"
description = "Test package"
authors = ["Tester"]
keywords = ["test"]

[stage]
include = ["otls/**", "bin/**"]
exclude = ["excluded_link/**"]
"#,
    )
    .unwrap();
    fs::write(dir.path().join("README.md"), "# Test").unwrap();
    fs::create_dir_all(dir.path().join("otls")).unwrap();
    fs::write(dir.path().join("otls/tool.hda"), b"hda").unwrap();
    fs::write(dir.path().join(".gitignore"), "build/\nignored_link/\n").unwrap();

    // Non-ignored linked folder (the worktree `bin/22.0` case).
    link_dir(external.path(), &dir.path().join("bin/22.0"));
    // Ignored via parent directory rule.
    link_dir(external.path(), &dir.path().join("build/cache"));
    // Ignored directly via trailing-slash directory rule.
    link_dir(external.path(), &dir.path().join("ignored_link"));
    // Excluded via `[stage].exclude`.
    link_dir(external.path(), &dir.path().join("excluded_link"));

    let manifest = hpm_package::PackageManifest::from_path(&dir.path().join("hpm.toml")).unwrap();
    let ignore = build_ignore_rules(dir.path()).unwrap();
    let filter = StageFilter::new(&manifest.stage, None).unwrap();

    let staged = collect_stage_entries(dir.path(), &ignore, Some(&filter), None).unwrap();
    let expected = vec![SkippedLink {
        path: "bin/22.0".to_string(),
        kind: SkippedLinkKind::Directory,
    }];
    assert_eq!(staged.skipped_links, expected);
    assert!(
        !staged
            .entries
            .iter()
            .any(|(_, dest)| dest.contains("plugin.dll")),
        "contents behind a linked folder are not copied: {:?}",
        staged.entries
    );

    // `stage_to_dir_report` (`hpm build`) surfaces the same skipped link.
    let build_out = TempDir::new().unwrap();
    let build_res =
        stage_to_dir_report(dir.path(), build_out.path(), &ignore, Some(&filter)).unwrap();
    assert_eq!(build_res.skipped_links, expected);

    // `pack_package` (`hpm pack`, including `--solid`) surfaces the warning once.
    let pack_out = TempDir::new().unwrap();
    let outcome = pack_package(PackRequest {
        dir: dir.path().to_path_buf(),
        output_dir: pack_out.path().to_path_buf(),
        key: None,
        platform: None,
        target: hpm_package::NativePackageTarget::Generic,
        verify_assets: false,
        solid: true,
    })
    .unwrap();
    let linked_warnings: Vec<String> = outcome
        .warnings
        .iter()
        .map(ToString::to_string)
        .filter(|w| w.contains("linked folder"))
        .collect();
    assert_eq!(linked_warnings.len(), 1, "{:?}", outcome.warnings);
    assert!(
        linked_warnings[0].contains("bin/22.0"),
        "{:?}",
        linked_warnings
    );
    assert!(
        !outcome.warnings.iter().any(|w| {
            let s = w.to_string();
            s.contains("build/cache") || s.contains("ignored_link") || s.contains("excluded_link")
        }),
        "ignored/excluded links must not warn: {:?}",
        outcome.warnings
    );
}

/// A broken link (dangling symlink on Unix, junction to a deleted target on
/// Windows) is reported in `skipped_links` without failing staging.
#[test]
fn broken_link_is_reported_in_skipped_links() {
    let dir = TempDir::new().unwrap();
    create_test_package(dir.path());
    fs::create_dir_all(dir.path().join("lib")).unwrap();

    #[cfg(unix)]
    std::os::unix::fs::symlink("nowhere", dir.path().join("lib/dead")).unwrap();
    #[cfg(windows)]
    {
        let target = TempDir::new().unwrap();
        let target_path = target.path().to_path_buf();
        link_dir(&target_path, &dir.path().join("lib/dead"));
        drop(target);
    }

    // A broken link under a `name/` rule stays quiet.
    fs::write(dir.path().join(".hpmignore"), "gone/\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("nowhere", dir.path().join("lib/gone")).unwrap();
    #[cfg(windows)]
    {
        let target = TempDir::new().unwrap();
        link_dir(target.path(), &dir.path().join("lib/gone"));
    }

    let ignore = build_ignore_rules(dir.path()).unwrap();
    let staged = collect_stage_entries(dir.path(), &ignore, None, None).unwrap();
    assert_eq!(staged.skipped_links.len(), 1, "{:?}", staged.skipped_links);
    assert_eq!(staged.skipped_links[0].path, "lib/dead");
    assert!(matches!(
        staged.skipped_links[0].kind,
        SkippedLinkKind::Broken { .. }
    ));
}
