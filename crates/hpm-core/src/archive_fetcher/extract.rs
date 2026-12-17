//! Pure archive extraction: format sniffing, ZIP and tar.gz extraction,
//! common-root-prefix stripping, and path-traversal safety validation.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::{Path, PathBuf};
use tracing::{debug, warn};

use super::FetchError;

/// Detected archive container format.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ArchiveFormat {
    Zip,
    TarGz,
    /// A tar compressed as one zstd stream (`hpm pack --solid`).
    TarZst,
}

/// The largest zstd window (log2) a solid archive may ask the decoder for.
/// `hpm pack` writes 27 (128 MiB), the limit stock zstd decoders accept
/// unasked; 30 (1 GiB) leaves room for a larger window later while still
/// bounding the memory one archive can make the decoder allocate.
const ZSTD_WINDOW_LOG_MAX: u32 = 30;

/// Sniff the archive format from the file's leading bytes.
///
/// We never trust the URL or filename extension — registry URLs frequently
/// disagree with their actual payload. ZIP starts with the local-file-header
/// magic `50 4B 03 04`; gzip (and therefore tar.gz) starts with `1F 8B`.
fn detect_archive_format(archive_path: &Path) -> Result<ArchiveFormat, FetchError> {
    let mut file = std::fs::File::open(archive_path)?;
    let mut magic = [0u8; 4];
    let n = file.read(&mut magic)?;
    if n >= 4 && &magic[0..4] == b"PK\x03\x04" {
        return Ok(ArchiveFormat::Zip);
    }
    if n >= 2 && magic[0] == 0x1F && magic[1] == 0x8B {
        return Ok(ArchiveFormat::TarGz);
    }
    if n >= 4 && magic == [0x28, 0xB5, 0x2F, 0xFD] {
        return Ok(ArchiveFormat::TarZst);
    }
    Err(FetchError::ExtractionError(format!(
        "Unrecognized archive format (magic bytes: {:02X?}); expected ZIP (PK..), gzip/tar.gz (1F 8B) or zstd/tar.zst (28 B5 2F FD)",
        &magic[..n]
    )))
}

/// Extract an archive to the target directory (blocking operation).
///
/// Dispatches to the ZIP or tar.gz extractor based on magic bytes — registry
/// URLs lie about formats, so the file's content is the source of truth.
/// This is a standalone function designed to be called from `spawn_blocking`.
pub(super) fn extract_archive_sync(
    archive_path: &Path,
    target_dir: &Path,
) -> Result<(), FetchError> {
    extract_with_limits(archive_path, target_dir, ExtractLimits::DEFAULT)
}

/// How much one archive may expand to. Far above any real package (Houdini
/// packages run to tens of gigabytes), these only stop an archive built to
/// fill the disk or exhaust inodes.
#[derive(Clone, Copy, Debug)]
struct ExtractLimits {
    entries: u64,
    bytes: u64,
}

impl ExtractLimits {
    const DEFAULT: Self = Self {
        entries: 1_000_000,
        bytes: 256 * 1024 * 1024 * 1024,
    };
}

/// What is left of an [`ExtractLimits`] as entries are extracted.
struct ExtractBudget {
    entries: u64,
    bytes: u64,
}

impl ExtractBudget {
    fn new(limits: ExtractLimits) -> Self {
        Self {
            entries: limits.entries,
            bytes: limits.bytes,
        }
    }

    fn take_entry(&mut self) -> Result<(), FetchError> {
        self.entries = self.entries.checked_sub(1).ok_or_else(|| {
            FetchError::ExtractionError("archive has too many entries".to_string())
        })?;
        Ok(())
    }

    /// Copy `reader` into `writer`, refusing to write more than the bytes
    /// left in the budget.
    fn copy(
        &mut self,
        reader: &mut impl Read,
        writer: &mut impl std::io::Write,
    ) -> Result<(), FetchError> {
        let copied = std::io::copy(&mut reader.take(self.bytes), writer)?;
        let mut probe = [0u8; 1];
        if reader.read(&mut probe)? > 0 {
            return Err(FetchError::ExtractionError(
                "archive expands past the extraction size limit".to_string(),
            ));
        }
        self.bytes -= copied;
        Ok(())
    }
}

fn extract_with_limits(
    archive_path: &Path,
    target_dir: &Path,
    limits: ExtractLimits,
) -> Result<(), FetchError> {
    let mut budget = ExtractBudget::new(limits);
    match detect_archive_format(archive_path)? {
        ArchiveFormat::Zip => extract_zip_sync(archive_path, target_dir, &mut budget),
        ArchiveFormat::TarGz => extract_tar_sync(
            || Ok(Box::new(GzDecoder::new(std::fs::File::open(archive_path)?))),
            target_dir,
            &mut budget,
        ),
        ArchiveFormat::TarZst => extract_tar_sync(
            || {
                let file = std::io::BufReader::new(std::fs::File::open(archive_path)?);
                let mut decoder = zstd::stream::read::Decoder::with_buffer(file)?;
                decoder.window_log_max(ZSTD_WINDOW_LOG_MAX)?;
                Ok(Box::new(decoder))
            },
            target_dir,
            &mut budget,
        ),
    }
}

/// Extract a ZIP archive to the target directory (blocking operation).
fn extract_zip_sync(
    archive_path: &Path,
    target_dir: &Path,
    budget: &mut ExtractBudget,
) -> Result<(), FetchError> {
    let file = std::fs::File::open(archive_path)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| FetchError::ExtractionError(e.to_string()))?;

    // The central directory states the entry count up front.
    if archive.len() as u64 > budget.entries {
        return Err(FetchError::ExtractionError(
            "archive has too many entries".to_string(),
        ));
    }

    // Resolve the layout: hpackage (strip `{slug}/`, skip root `{slug}.json`),
    // Git-style single root dir (strip it), or flat (extract as-is).
    let layout = archive_layout_sync(&archive)?;

    // Create target directory
    std::fs::create_dir_all(target_dir)?;

    for i in 0..archive.len() {
        budget.take_entry()?;
        let mut file = archive
            .by_index(i)
            .map_err(|e| FetchError::ExtractionError(e.to_string()))?;

        let name = file
            .name()
            .map_err(|e| FetchError::ExtractionError(e.to_string()))?
            .to_string();
        if file.enclosed_name().is_none() {
            warn!("Skipping file with invalid path in archive: {name}");
            continue;
        }
        // The path rule reads the entry's own name, whose separator is `/`
        // (APPNOTE 4.4.17.1). `enclosed_name()` rebuilds it as a native path,
        // with `\` separators on Windows, which the rule refuses, so every
        // nested entry failed there.
        let raw_path = PathBuf::from(&name);
        let Some(relative_path) = layout.target_for(&name, &raw_path)? else {
            continue;
        };

        let target_path = target_dir.join(&relative_path);

        // A zip stores a symlink as an entry whose *content* is the target
        // path, flagged only in the Unix mode bits. Nothing here inspected
        // those, so such an entry was written out as a regular file holding a
        // path string — a silently corrupt install rather than a refused one.
        // Skipping matches the tar path and keeps the extractor's long-
        // standing "we do not materialise links" posture, which is what makes
        // path-traversal validation sufficient: a link is the one entry type
        // that can redirect a *later* entry's write outside the target
        // directory, and validating its target at creation time would not stop
        // that. `hpm pack` resolves symlinks to their contents, so its own
        // archives never contain one.
        if is_symlink_entry(&file) {
            warn!(
                "Skipping symlink entry in archive: {} (links are not extracted)",
                relative_path.display()
            );
            continue;
        }

        if file.is_dir() {
            std::fs::create_dir_all(&target_path)?;
        } else {
            // Ensure parent directory exists
            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent)?;
            }

            let mut outfile = std::fs::File::create(&target_path)?;
            budget.copy(&mut file, &mut outfile)?;
            drop(outfile);

            #[cfg(unix)]
            finalize_mode(&target_path, file.unix_mode())?;
        }
    }

    Ok(())
}

/// Whether a zip entry describes a symbolic link.
///
/// Zip has no dedicated link record: the type lives in the high bits of the
/// Unix mode an archive optionally carries (`S_IFMT` == `S_IFLNK`), and the
/// entry's payload is the target path. Producers on non-Unix hosts record no
/// mode at all, in which case there is nothing to detect and nothing to skip.
/// Checked on every platform, not just Unix — a Windows install must make the
/// same file set as a Linux one, or the same archive yields different trees.
fn is_symlink_entry(file: &zip::read::ZipFile<'_, std::fs::File>) -> bool {
    const S_IFMT: u32 = 0o170000;
    const S_IFLNK: u32 = 0o120000;
    file.unix_mode()
        .is_some_and(|mode| mode & S_IFMT == S_IFLNK)
}

/// Resolve the extraction layout of a zip archive (blocking operation).
fn archive_layout_sync(
    archive: &zip::ZipArchive<std::fs::File>,
) -> Result<ExtractPlan, FetchError> {
    if archive.is_empty() {
        return Ok(ExtractPlan::default());
    }

    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let name = archive
            .name_for_index(i)
            .ok_or_else(|| FetchError::ExtractionError("Invalid archive entry".to_string()))?
            .map_err(|e| FetchError::ExtractionError(e.to_string()))?;
        names.push(name.into_owned());
    }
    Ok(resolve_archive_layout(&names))
}

/// Resolved extraction layout: a root prefix to strip from every entry, and
/// an optional exact entry name to skip entirely.
#[derive(Debug, Default, PartialEq, Eq)]
struct ExtractPlan {
    strip_prefix: Option<PathBuf>,
    skip_entry: Option<String>,
}

impl ExtractPlan {
    /// Where the entry named `name` (its raw archive name) with path `raw`
    /// lands, relative to the target directory: `None` for the skipped root
    /// json and for the stripped root directory itself, and an error for a
    /// path that would escape the target.
    fn target_for(&self, name: &str, raw: &Path) -> Result<Option<PathBuf>, FetchError> {
        if self.skip_entry.as_deref() == Some(name) {
            return Ok(None);
        }
        let relative = match &self.strip_prefix {
            Some(prefix) => raw.strip_prefix(prefix).unwrap_or(raw),
            None => raw,
        };
        confined_relative_path(relative)
    }
}

/// Decide how to extract based on the entry names.
///
/// Tries the hpackage layout first (`hpm pack` output: `{slug}.json` at the
/// root next to a `{slug}/` content folder), then the Git/SideFX
/// single-root-directory convention, then falls back to as-is extraction
/// (legacy flat hpm archives).
fn resolve_archive_layout(names: &[String]) -> ExtractPlan {
    if let Some((prefix, root_json)) = find_hpackage_layout(names) {
        return ExtractPlan {
            strip_prefix: Some(prefix),
            skip_entry: Some(root_json),
        };
    }
    ExtractPlan {
        strip_prefix: find_common_root_prefix(names),
        skip_entry: None,
    }
}

/// Detect the Houdini "hpackage" layout `hpm pack` produces: exactly one
/// root-level `{slug}.json` plus every other entry under `{slug}/`.
///
/// Returns `(content_prefix, root_json_name)`. The json is skipped on
/// install: it exists so a *manual* extraction into a Houdini packages
/// directory works without HPM; HPM-managed installs generate their own
/// package jsons, and the content is installed flat (prefix stripped) like
/// every other layout.
///
/// Legacy flat hpm archives (content at the root next to `{slug}.json`) do
/// not match — any root entry besides the json breaks the "everything under
/// `{slug}/`" requirement — and keep their as-is extraction.
fn find_hpackage_layout(names: &[String]) -> Option<(PathBuf, String)> {
    let mut json_stem: Option<&str> = None;
    for name in names {
        if !name.contains('/') {
            let stem = name.strip_suffix(".json")?; // non-json root entry: not hpackage
            if json_stem.is_some() {
                return None; // two root jsons: ambiguous, leave as-is
            }
            json_stem = Some(stem);
        }
    }
    let stem = json_stem?;
    let dir_prefix = format!("{}/", stem);
    let json_name = format!("{}.json", stem);
    for name in names {
        if name == &json_name {
            continue;
        }
        if !name.starts_with(&dir_prefix) {
            return None;
        }
    }
    Some((PathBuf::from(stem), json_name))
}

/// Find a common single-component root directory across a set of archive entry names.
///
/// Returns `Some(prefix)` only if every entry lies *under* the same first path
/// component (compared as a whole component, not as a string prefix) — the
/// Git/SideFX convention where everything sits under one
/// `pkg-name-version/` directory. A root-level file means there is no
/// common root (stripping would drop it), and `..` is never a root.
fn find_common_root_prefix(names: &[String]) -> Option<PathBuf> {
    let mut root: Option<&str> = None;
    for name in names {
        let (first, _rest) = name.split_once('/')?;
        match root {
            None => root = Some(first),
            Some(r) if r == first => {}
            Some(_) => return None,
        }
    }
    root.filter(|r| !r.is_empty() && *r != "..")
        .map(PathBuf::from)
}

/// Extract a compressed tar archive to the target directory (blocking
/// operation). `open` yields a fresh decompressed stream of the archive each
/// time it is called (gzip or zstd).
fn extract_tar_sync(
    open: impl Fn() -> std::io::Result<Box<dyn Read>>,
    target_dir: &Path,
    budget: &mut ExtractBudget,
) -> Result<(), FetchError> {
    // Pass 1: enumerate entry names so we can detect a common root prefix.
    // The tar crate's `Archive` is single-pass, so we open it twice.
    let names = {
        let mut archive = tar::Archive::new(open()?);
        let mut names = Vec::new();
        for entry in archive
            .entries()
            .map_err(|e| FetchError::ExtractionError(e.to_string()))?
        {
            let entry = entry.map_err(|e| FetchError::ExtractionError(e.to_string()))?;
            if names.len() as u64 >= budget.entries {
                return Err(FetchError::ExtractionError(
                    "archive has too many entries".to_string(),
                ));
            }
            let path = entry
                .path()
                .map_err(|e| FetchError::ExtractionError(e.to_string()))?;
            names.push(path.to_string_lossy().into_owned());
        }
        names
    };
    let layout = resolve_archive_layout(&names);

    std::fs::create_dir_all(target_dir)?;

    // Pass 2: extract.
    let mut archive = tar::Archive::new(open()?);

    for entry in archive
        .entries()
        .map_err(|e| FetchError::ExtractionError(e.to_string()))?
    {
        budget.take_entry()?;
        let mut entry = entry.map_err(|e| FetchError::ExtractionError(e.to_string()))?;
        let raw_path = entry
            .path()
            .map_err(|e| FetchError::ExtractionError(e.to_string()))?
            .into_owned();

        let Some(relative_path) = layout.target_for(&raw_path.to_string_lossy(), &raw_path)? else {
            continue;
        };

        let target_path = target_dir.join(&relative_path);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            std::fs::create_dir_all(&target_path)?;
        } else if entry_type.is_file() {
            if let Some(parent) = target_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut outfile = std::fs::File::create(&target_path)?;
            budget.copy(&mut entry, &mut outfile)?;
            drop(outfile);

            #[cfg(unix)]
            finalize_mode(&target_path, entry.header().mode().ok())?;
        } else {
            // Symlinks, hardlinks, devices, etc. — skipped intentionally to
            // keep the same security posture as the ZIP path (which doesn't
            // honor symlinks either).
            debug!(
                "Skipping non-regular tar entry: {} ({:?})",
                relative_path.display(),
                entry_type
            );
        }
    }

    Ok(())
}

/// Apply an extracted file's Unix mode, restoring the executable bit when the
/// archive lost it.
///
/// `declared` is the mode the archive carries for the entry (`None` for a zip
/// written by a non-Unix producer, which records no mode at all). Normally it
/// is applied verbatim. The exception is the case this function exists for:
/// archives reach us from arbitrary hosts — GitHub Releases, SideFX hpack,
/// a studio's own S3 bucket, a contributor's `zip` on Windows — and a great
/// many zip producers drop Unix modes, stamping every entry 0o644. Extracting
/// such an archive faithfully yields a package whose shipped programs cannot
/// be spawned: `Permission denied (os error 13)` on Unix, while the identical
/// package works on Windows, where executability is not a file mode.
///
/// So when the resulting mode has no executable bit but the file's leading
/// bytes identify it as a program (ELF, Mach-O, or a `#!` script), the bit is
/// restored, mirroring the read bits so the mode stays consistent with the
/// declared access (0o644 -> 0o755, 0o640 -> 0o750). Only ever additive: a
/// mode that already declares execute is untouched, and a file that isn't a
/// program is never made executable.
///
/// This grants no privilege a well-formed archive couldn't claim for itself by
/// declaring 0o755 — and hpm already runs `[scripts]` programs out of the
/// installed tree. Archives are checksum-verified against the registry entry
/// before they get here, when the entry carries a checksum; the Ed25519
/// signature is *not* checked, because hpm does not verify signatures at all
/// yet (see `docs/security.md`).
///
/// The rule itself lives in [`crate::exec_mode`], which also applies it to
/// trees installed before this extractor existed — those are never
/// re-extracted, so extraction-time repair alone never reaches them.
#[cfg(unix)]
fn finalize_mode(target_path: &Path, declared: Option<u32>) -> Result<(), FetchError> {
    use std::os::unix::fs::PermissionsExt;

    // Only owner bits and read/execute for group and other: setuid, setgid
    // and sticky bits, and group or world write, are never taken from an
    // archive (on a shared node they would let other users run as the
    // installer or rewrite the package after the install).
    let mode = declared.unwrap_or(0o644) & 0o755;
    let repaired = crate::exec_mode::repaired_mode(mode, target_path);
    if repaired != mode {
        debug!(
            "Restoring executable bit on {} (archive declared {:04o})",
            target_path.display(),
            mode
        );
    }

    // With no declared mode and nothing to repair there is nothing to say
    // about this file — leave whatever `File::create` produced under the
    // caller's umask, as before.
    if declared.is_some() || repaired != mode {
        std::fs::set_permissions(target_path, std::fs::Permissions::from_mode(repaired))?;
    }
    Ok(())
}

/// The path an archive entry is written to, relative to the target
/// directory, or `None` for an entry that names the root itself. Every
/// extracted entry goes through here; the rule is
/// [`hpm_package::path_util::confined_relative_path`].
fn confined_relative_path(path: &Path) -> Result<Option<PathBuf>, FetchError> {
    let relative = hpm_package::path_util::confined_relative_path(path)
        .map_err(|e| FetchError::PathTraversalDetected(e.0))?;
    Ok((!relative.as_os_str().is_empty()).then_some(relative))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    // Security tests for path traversal - CRITICAL, never delete
    // These tests validate archive extraction safety

    #[test]
    fn test_validate_path_safety() {
        // Safe paths
        assert!(confined_relative_path(Path::new("foo/bar/baz.txt")).is_ok());
        assert!(confined_relative_path(Path::new("src/lib.rs")).is_ok());

        // Unsafe paths
        assert!(confined_relative_path(Path::new("../etc/passwd")).is_err());
        assert!(confined_relative_path(Path::new("foo/../../etc/passwd")).is_err());
    }

    #[test]
    fn test_path_traversal_parent_directory() {
        // Path traversal with parent directory reference
        assert!(confined_relative_path(Path::new("../secret")).is_err());
    }

    #[test]
    fn test_path_traversal_embedded() {
        // Path traversal embedded in path
        assert!(confined_relative_path(Path::new("foo/../../../etc/passwd")).is_err());
    }

    #[test]
    fn test_path_traversal_windows_style() {
        // Windows-style path separators shouldn't bypass checks
        assert!(confined_relative_path(Path::new("..\\secret")).is_err());
    }

    // --- Archive format detection + tar.gz extraction ---
    //
    // Regression coverage: an extractor that hardcodes ZIP fails with
    // "Could not find EOCD" on a tar.gz upload, and registry URLs routinely
    // disagree with their payload's actual format. These tests pin both
    // formats end-to-end so the same class of regression can't ship
    // undetected.

    use flate2::Compression;
    use flate2::write::GzEncoder;

    /// Build an in-memory tar.gz with `entries` = (relative path, contents)
    /// nested under a single root directory `root_dir`. Mirrors the layout
    /// `pkg-name-version/...` produced by `tar -czf` in package CI.
    fn build_test_tar_gz(root_dir: &str, entries: &[(&str, &[u8])]) -> Vec<u8> {
        let buf = Vec::new();
        let gz = GzEncoder::new(buf, Compression::default());
        let mut tar = tar::Builder::new(gz);
        for (rel_path, contents) in entries {
            let full_path = format!("{}/{}", root_dir, rel_path);
            let mut header = tar::Header::new_gnu();
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append_data(&mut header, &full_path, *contents).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    #[test]
    fn test_detect_archive_format_zip() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.bin");
        // Minimal ZIP magic header — enough for sniffing, not enough to extract.
        std::fs::write(&path, b"PK\x03\x04rest").unwrap();
        assert_eq!(detect_archive_format(&path).unwrap(), ArchiveFormat::Zip);
    }

    #[test]
    fn test_detect_archive_format_tar_gz() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.bin");
        let bytes = build_test_tar_gz("pkg-1.0", &[("hpm.toml", b"[package]")]);
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(detect_archive_format(&path).unwrap(), ArchiveFormat::TarGz);
    }

    #[test]
    fn test_detect_archive_format_unknown() {
        let temp = TempDir::new().unwrap();
        let path = temp.path().join("a.bin");
        std::fs::write(&path, b"not an archive").unwrap();
        match detect_archive_format(&path) {
            Err(FetchError::ExtractionError(msg)) => {
                assert!(msg.contains("Unrecognized archive format"));
            }
            other => panic!("Expected ExtractionError, got {:?}", other),
        }
    }

    #[test]
    fn test_extract_tar_gz_strips_common_prefix() {
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.tar.gz");
        let extract_dir = temp.path().join("out");

        let bytes = build_test_tar_gz(
            "nodepilot-1.2.0",
            &[
                ("hpm.toml", b"[package]\nname = \"nodepilot\"\n"),
                ("python/main.py", b"print('hi')\n"),
            ],
        );
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        // Common root should be stripped — files land directly under extract_dir,
        // not under nodepilot-1.2.0/.
        assert!(extract_dir.join("hpm.toml").exists());
        assert!(extract_dir.join("python/main.py").exists());
        assert!(!extract_dir.join("nodepilot-1.2.0").exists());

        let manifest = std::fs::read_to_string(extract_dir.join("hpm.toml")).unwrap();
        assert!(manifest.contains("nodepilot"));
    }

    #[test]
    fn test_extract_dispatches_on_magic_not_extension() {
        // Even if the file is named `.zip`, a tar.gz payload should extract
        // successfully — content is the source of truth, not the filename.
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("misnamed.zip");
        let extract_dir = temp.path().join("out");

        let bytes = build_test_tar_gz("pkg-1.0", &[("data.txt", b"hello")]);
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();
        assert_eq!(
            std::fs::read_to_string(extract_dir.join("data.txt")).unwrap(),
            "hello"
        );
    }

    #[test]
    fn test_extract_tar_gz_rejects_path_traversal() {
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("evil.tar.gz");
        let extract_dir = temp.path().join("out");

        // The `tar::Builder` API rejects `..` paths at write time, so we
        // forge the entry by writing the malicious name straight into the
        // header's raw `name` bytes — matches what a hostile packager could
        // produce with a custom tar implementation.
        let buf = Vec::new();
        let gz = GzEncoder::new(buf, Compression::default());
        let mut tar = tar::Builder::new(gz);
        // Use a name that survives common-prefix stripping: prefix `pkg-1.0`
        // is identified and removed, leaving `../../escaped.txt` for the
        // safety validator to catch. This is the real attack shape — a
        // single-entry `../escape` would get its `..` eaten as the prefix.
        let mut header = tar::Header::new_old();
        let evil_name = b"pkg-1.0/../../escaped.txt";
        header.as_old_mut().name[..evil_name.len()].copy_from_slice(evil_name);
        let payload = b"pwn";
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, &payload[..]).unwrap();
        let bytes = tar.into_inner().unwrap().finish().unwrap();
        std::fs::write(&archive_path, &bytes).unwrap();

        match extract_archive_sync(&archive_path, &extract_dir) {
            Err(FetchError::PathTraversalDetected(_)) => {}
            other => panic!("Expected PathTraversalDetected, got {:?}", other),
        }
    }

    /// Build a tar.gz whose entry names are written verbatim into the
    /// header, so the test controls exactly what an archive carries.
    fn build_raw_tar_gz(entries: &[(&[u8], &[u8])]) -> Vec<u8> {
        let gz = GzEncoder::new(Vec::new(), Compression::default());
        let mut tar = tar::Builder::new(gz);
        for (name, contents) in entries {
            let mut header = tar::Header::new_old();
            header.as_old_mut().name[..name.len()].copy_from_slice(name);
            header.set_size(contents.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append(&header, *contents).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    }

    /// Archives made with `tar -czf pkg.tgz -C dir .` prefix every member
    /// with `./`, and real packages carry nested directories, spaces,
    /// non-ASCII names and dots inside names; all of them extract.
    #[test]
    fn test_extract_tar_gz_keeps_legitimate_names() {
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.tar.gz");
        let out = temp.path().join("out");
        let bytes = build_raw_tar_gz(&[
            (b"./hpm.toml", b"[package]"),
            (b"./otls/My Tool.hda", b"hda"),
            ("./docs/\u{e6}bler\u{f8}d.md".as_bytes(), b"doc"),
            (b"./docs/report..pdf", b"pdf"),
            (b"./a..b/c.txt", b"c"),
            (b"./python/pkg/deep/mod.py", b"py"),
        ]);
        std::fs::write(&archive_path, &bytes).unwrap();
        extract_archive_sync(&archive_path, &out).unwrap();
        for rel in [
            "hpm.toml",
            "otls/My Tool.hda",
            "docs/\u{e6}bler\u{f8}d.md",
            "docs/report..pdf",
            "a..b/c.txt",
            "python/pkg/deep/mod.py",
        ] {
            assert!(out.join(rel).is_file(), "{rel} missing");
        }
    }

    /// The same legitimate names through the zip extractor.
    #[test]
    fn test_extract_zip_keeps_legitimate_names() {
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let out = temp.path().join("out");
        let bytes = build_test_zip(&[
            ("hpm.toml", b"[package]"),
            ("otls/My Tool.hda", b"hda"),
            ("docs/\u{e6}bler\u{f8}d.md", b"doc"),
            ("docs/report..pdf", b"pdf"),
            ("a..b/c.txt", b"c"),
        ]);
        std::fs::write(&archive_path, &bytes).unwrap();
        extract_archive_sync(&archive_path, &out).unwrap();
        for rel in [
            "hpm.toml",
            "otls/My Tool.hda",
            "docs/\u{e6}bler\u{f8}d.md",
            "docs/report..pdf",
            "a..b/c.txt",
        ] {
            assert!(out.join(rel).is_file(), "{rel} missing");
        }
    }

    /// Append a header-only extension record (GNU long name or PAX) whose
    /// payload carries the next entry's real path.
    fn append_path_record(
        tar: &mut tar::Builder<GzEncoder<Vec<u8>>>,
        kind: tar::EntryType,
        payload: &[u8],
    ) {
        let mut header = tar::Header::new_gnu();
        let name: &[u8] = if kind == tar::EntryType::XHeader {
            b"PaxHeaders/x"
        } else {
            b"././@LongLink"
        };
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
        header.set_entry_type(kind);
        header.set_size(payload.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, payload).unwrap();
    }

    /// A tar member naming an absolute path is refused and nothing is
    /// written outside the target, whichever way the archive spells the
    /// path: the ustar name field, a GNU long-name record, or a PAX `path`.
    #[test]
    fn test_extract_tar_gz_refuses_absolute_members() {
        for spelling in ["ustar", "gnu-longname", "pax"] {
            let temp = TempDir::new().unwrap();
            let archive_path = temp.path().join("evil.tar.gz");
            let out = temp.path().join("out");
            let escaped = temp.path().join(format!("escaped-{spelling}.txt"));
            let abs = escaped.to_str().unwrap().as_bytes().to_vec();

            let gz = GzEncoder::new(Vec::new(), Compression::default());
            let mut tar = tar::Builder::new(gz);
            let mut legit = tar::Header::new_old();
            legit.as_old_mut().name[..10].copy_from_slice(b"pkg/a.txt\0");
            legit.set_size(1);
            legit.set_mode(0o644);
            legit.set_cksum();
            tar.append(&legit, &b"a"[..]).unwrap();

            let mut header = tar::Header::new_gnu();
            match spelling {
                "ustar" => {
                    header.as_gnu_mut().unwrap().name[..abs.len()].copy_from_slice(&abs);
                }
                "gnu-longname" => {
                    let mut payload = abs.clone();
                    payload.push(0);
                    append_path_record(&mut tar, tar::EntryType::GNULongName, &payload);
                    header.as_gnu_mut().unwrap().name[..5].copy_from_slice(b"short");
                }
                _ => {
                    let record = format!(" path={}\n", escaped.display());
                    // PAX records are "<len> <key>=<value>\n", len counting its
                    // own digits. Iterate to the fixed point: a long temp path
                    // (Windows) makes len three digits, and a len that is off
                    // by one makes the reader drop the record, so the test
                    // never reached the absolute path it is about.
                    let mut len = record.len();
                    loop {
                        let total = len.to_string().len() + record.len();
                        if total == len {
                            break;
                        }
                        len = total;
                    }
                    let payload = format!("{len}{record}");
                    append_path_record(&mut tar, tar::EntryType::XHeader, payload.as_bytes());
                    header.as_gnu_mut().unwrap().name[..5].copy_from_slice(b"short");
                }
            }
            header.set_entry_type(tar::EntryType::Regular);
            header.set_size(3);
            header.set_mode(0o644);
            header.set_cksum();
            tar.append(&header, &b"pwn"[..]).unwrap();
            let bytes = tar.into_inner().unwrap().finish().unwrap();
            std::fs::write(&archive_path, &bytes).unwrap();

            let result = extract_archive_sync(&archive_path, &out);
            assert!(!escaped.exists(), "{spelling}: wrote outside the target");
            assert!(
                matches!(result, Err(FetchError::PathTraversalDetected(_))),
                "{spelling}: expected PathTraversalDetected, got {result:?}"
            );
        }
    }

    /// Windows-form names are refused on every host, so one archive yields
    /// one tree everywhere; near-misses with dots inside names are kept.
    #[test]
    fn windows_form_names_are_refused_everywhere() {
        for bad in [
            "\\\\server\\share\\x",
            "C:\\x",
            "C:x",
            "\\x",
            "pkg\\..\\x",
            "a:b",
            "pkg/a\u{0}b",
            "/abs/x",
            "pkg//abs/../../x",
        ] {
            assert!(
                matches!(
                    confined_relative_path(Path::new(bad)),
                    Err(FetchError::PathTraversalDetected(_))
                ),
                "accepted {bad:?}"
            );
        }
        for good in ["report..pdf", "a..b/c", "./x/./y", ".hidden/f", "...", "x."] {
            assert!(
                matches!(confined_relative_path(Path::new(good)), Ok(Some(_))),
                "refused {good:?}"
            );
        }
        assert!(matches!(confined_relative_path(Path::new("./")), Ok(None)));
    }

    mod confinement_properties {
        use super::*;
        use proptest::prelude::*;

        fn component() -> impl Strategy<Value = &'static str> {
            prop::sample::select(vec![
                "a", "b.txt", "..", ".", "", "C:", "c:x", "\\x", "x\\..", "...", "a b",
            ])
        }

        proptest! {
            /// Whatever an archive names, an accepted path is made only of
            /// plain components and stays inside the target directory.
            #[test]
            fn accepted_paths_stay_inside_the_target(
                parts in prop::collection::vec(component(), 1..6),
                absolute in any::<bool>(),
            ) {
                let joined = parts.join("/");
                let name = if absolute { format!("/{joined}") } else { joined };
                if let Ok(Some(relative)) = confined_relative_path(Path::new(&name)) {
                    prop_assert!(relative
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_))));
                    let target = Path::new("/target");
                    prop_assert!(target.join(&relative).starts_with(target));
                    // Checked per name: the joined path uses the host's
                    // separator, `\\` on Windows.
                    prop_assert!(relative
                        .iter()
                        .all(|name| !name.to_string_lossy().contains(['\\', ':'])));
                }
            }
        }
    }

    /// An archive that expands past the size or entry limit is refused and
    /// stops writing at the limit; one within both extracts in full.
    #[test]
    fn extraction_stops_at_the_size_and_entry_limits() {
        let limits = ExtractLimits {
            entries: 4,
            bytes: 1000,
        };
        type Entries = Vec<(&'static str, Vec<u8>)>;
        let cases: [(&str, Entries, bool); 3] = [
            (
                "within",
                vec![("a.txt", vec![b'a'; 600]), ("b.txt", vec![b'b'; 400])],
                true,
            ),
            (
                "too big",
                vec![("a.txt", vec![b'a'; 600]), ("b.txt", vec![b'b'; 401])],
                false,
            ),
            (
                "too many",
                (0..5)
                    .map(|i| (["1", "2", "3", "4", "5"][i], vec![b'x']))
                    .collect(),
                false,
            ),
        ];
        for (label, entries, ok) in cases {
            let refs: Vec<(&str, &[u8])> =
                entries.iter().map(|(n, c)| (*n, c.as_slice())).collect();
            for (format, bytes) in [
                ("zip", build_test_zip(&refs)),
                ("tar.gz", build_test_tar_gz("pkg", &refs)),
            ] {
                let temp = TempDir::new().unwrap();
                let archive = temp.path().join("a.bin");
                std::fs::write(&archive, &bytes).unwrap();
                let out = temp.path().join("out");
                let result = extract_with_limits(&archive, &out, limits);
                assert_eq!(result.is_ok(), ok, "{label} {format}: {result:?}");
                let written: u64 = walkdir::WalkDir::new(&out)
                    .into_iter()
                    .filter_map(|e| e.ok())
                    .filter(|e| e.file_type().is_file())
                    .map(|e| e.metadata().unwrap().len())
                    .sum();
                assert!(written <= limits.bytes, "{label} {format}: wrote {written}");
            }
        }
    }

    /// Special and group/world-write bits in an archive never reach disk:
    /// on a shared node, setuid binaries or files other users can rewrite
    /// would outlive the install. Read and execute bits are kept.
    #[cfg(unix)]
    #[test]
    fn special_and_shared_write_bits_are_dropped() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let out = temp.path().join("out");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            for (name, mode) in [
                ("suid", 0o4755),
                ("sgid", 0o2755),
                ("sticky", 0o1755),
                ("shared", 0o666),
                ("world", 0o777),
            ] {
                let options = zip::write::SimpleFileOptions::default().unix_permissions(mode);
                zip.start_file(format!("pkg/{name}"), options).unwrap();
                zip.write_all(b"data").unwrap();
            }
            zip.finish().unwrap();
        }
        std::fs::write(&archive_path, buf.into_inner()).unwrap();
        extract_archive_sync(&archive_path, &out).unwrap();
        let mode = |p: &str| std::fs::metadata(out.join(p)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(mode("suid"), 0o755);
        assert_eq!(mode("sgid"), 0o755);
        assert_eq!(mode("sticky"), 0o755);
        assert_eq!(mode("shared"), 0o644);
        assert_eq!(mode("world"), 0o755);

        // Tar headers carry the special bits verbatim.
        let gz = GzEncoder::new(Vec::new(), Compression::default());
        let mut tar = tar::Builder::new(gz);
        for (name, mode) in [("pkg/suid", 0o4755), ("pkg/sgid", 0o2775)] {
            let mut header = tar::Header::new_gnu();
            header.set_size(4);
            header.set_mode(mode);
            header.set_cksum();
            tar.append_data(&mut header, name, &b"data"[..]).unwrap();
        }
        let tar_path = temp.path().join("pkg.tar.gz");
        std::fs::write(&tar_path, tar.into_inner().unwrap().finish().unwrap()).unwrap();
        let tar_out = temp.path().join("tar-out");
        extract_archive_sync(&tar_path, &tar_out).unwrap();
        let mode = |p: &str| {
            std::fs::metadata(tar_out.join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode("suid"), 0o755);
        assert_eq!(mode("sgid"), 0o755);
    }

    /// Only Stored and Deflated entries are decoded: an entry declaring
    /// another codec (zstd, bzip2, LZMA, ...) is refused as unsupported
    /// rather than handed to that codec's decoder.
    #[test]
    fn entries_in_other_codecs_are_refused() {
        // A stored zip with its method fields rewritten to another codec.
        let stored = build_test_zip(&[("pkg/data.txt", b"hello")]);
        for method in [12u16, 14, 93, 95, 98] {
            let mut bytes = stored.clone();
            for (signature, offset) in [(b"PK\x03\x04", 8usize), (b"PK\x01\x02", 10usize)] {
                let at = bytes
                    .windows(4)
                    .position(|w| w == signature)
                    .expect("zip header present");
                bytes[at + offset..at + offset + 2].copy_from_slice(&method.to_le_bytes());
            }
            let temp = TempDir::new().unwrap();
            let archive = temp.path().join("a.zip");
            std::fs::write(&archive, &bytes).unwrap();
            let err = extract_archive_sync(&archive, &temp.path().join("out")).unwrap_err();
            assert!(
                err.to_string().to_lowercase().contains("not supported")
                    || err.to_string().to_lowercase().contains("unsupported"),
                "method {method}: {err}"
            );
        }
    }

    #[test]
    fn test_find_common_root_prefix_no_shared_root() {
        let names = vec!["a/x".to_string(), "b/y".to_string()];
        assert!(find_common_root_prefix(&names).is_none());
    }

    #[test]
    fn test_find_common_root_prefix_single_root() {
        let names = vec!["pkg-1.0/a".to_string(), "pkg-1.0/b/c".to_string()];
        assert_eq!(
            find_common_root_prefix(&names),
            Some(PathBuf::from("pkg-1.0"))
        );
    }

    /// Build an in-memory zip with the given (name, contents) entries.
    fn build_test_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        use std::io::Write;
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            for (name, contents) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(contents).unwrap();
            }
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn test_extract_zip_hpackage_layout_strips_wrapper_and_skips_root_json() {
        // The layout `hpm pack` produces: {slug}.json at the root, all
        // content under {slug}/. Install must strip the wrapper (flat
        // install tree, hpm.toml at the root) and skip the root json
        // (HPM generates its own package jsons; the shipped one exists for
        // manual no-HPM extraction into a Houdini packages directory).
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let extract_dir = temp.path().join("out");

        let bytes = build_test_zip(&[
            (
                "tumblerig.json",
                b"{\"hpath\": \"$HOUDINI_PACKAGE_PATH/tumblerig\"}",
            ),
            ("tumblerig/hpm.toml", b"[package]\nname = \"TumbleRig\"\n"),
            ("tumblerig/otls/tool.hda", b"hda"),
        ]);
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        assert!(extract_dir.join("hpm.toml").exists());
        assert!(extract_dir.join("otls/tool.hda").exists());
        assert!(!extract_dir.join("tumblerig").exists());
        assert!(!extract_dir.join("tumblerig.json").exists());
    }

    #[test]
    fn test_extract_zip_legacy_flat_layout_unchanged() {
        // Pre-hpackage hpm archives: content at the root next to the json.
        // No wrapper to strip; everything (json included) extracts as-is.
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let extract_dir = temp.path().join("out");

        let bytes = build_test_zip(&[
            ("tumblerig.json", b"{}"),
            ("hpm.toml", b"[package]\nname = \"TumbleRig\"\n"),
            ("otls/tool.hda", b"hda"),
        ]);
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        assert!(extract_dir.join("hpm.toml").exists());
        assert!(extract_dir.join("otls/tool.hda").exists());
        assert!(extract_dir.join("tumblerig.json").exists());
    }

    /// A 4-byte ELF header is enough for the magic probe; the payload never
    /// gets executed, only sniffed. Every test using it is Unix-only.
    #[cfg(unix)]
    const ELF_STUB: &[u8] = b"\x7fELFrest-of-a-binary";

    /// Regression: `hpm pack` shipped every zip entry as 0o644, so the
    /// executable a package declares in `[scripts]` extracted non-executable
    /// and every Unix spawn failed with `Permission denied (os error 13)`.
    /// The archive is repaired on the way out when its content says it is a
    /// program.
    #[cfg(unix)]
    #[test]
    fn test_extract_zip_restores_lost_executable_bit() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let extract_dir = temp.path().join("out");

        // build_test_zip uses SimpleFileOptions::default() — i.e. exactly the
        // 0o644-for-everything archive the old packer produced.
        let bytes = build_test_zip(&[
            ("pkg/hpm.toml", b"[package]"),
            ("pkg/bin/tt_setup", ELF_STUB),
            ("pkg/scripts/setup.sh", b"#!/bin/sh\necho hi\n"),
            ("pkg/otls/tool.hda", b"not a program"),
        ]);
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        let mode = |p: &str| {
            std::fs::metadata(extract_dir.join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("bin/tt_setup"), 0o755, "ELF binary must be runnable");
        assert_eq!(
            mode("scripts/setup.sh"),
            0o755,
            "#! script must be runnable"
        );
        // Plain data is never granted execute.
        assert_eq!(mode("otls/tool.hda"), 0o644);
    }

    /// The repair is additive only: an archive that already declares a mode
    /// keeps it, and a restrictive mode isn't widened beyond its read bits.
    #[cfg(unix)]
    #[test]
    fn test_extract_zip_preserves_declared_modes() {
        use std::io::Write;
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let extract_dir = temp.path().join("out");

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let owner_only = zip::write::SimpleFileOptions::default().unix_permissions(0o640);
            zip.start_file("pkg/bin/private_tool", owner_only).unwrap();
            zip.write_all(ELF_STUB).unwrap();
            let already_exec = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            zip.start_file("pkg/bin/tool", already_exec).unwrap();
            zip.write_all(ELF_STUB).unwrap();
            zip.finish().unwrap();
        }
        std::fs::write(&archive_path, buf.into_inner()).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        let mode = |p: &str| {
            std::fs::metadata(extract_dir.join(p))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        // 0o640 gains execute only where read was granted — group/other stay shut.
        assert_eq!(mode("bin/private_tool"), 0o750);
        assert_eq!(mode("bin/tool"), 0o755);
    }

    /// Same repair on the tar.gz path, which third-party hosts also serve.
    #[cfg(unix)]
    #[test]
    fn test_extract_tar_gz_restores_lost_executable_bit() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.tar.gz");
        let extract_dir = temp.path().join("out");

        // build_test_tar_gz stamps every entry 0o644.
        let bytes = build_test_tar_gz(
            "pkg-1.0",
            &[("hpm.toml", b"[package]"), ("bin/tool", ELF_STUB)],
        );
        std::fs::write(&archive_path, &bytes).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        let mode = std::fs::metadata(extract_dir.join("bin/tool"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o755);
    }

    /// Regression: a zip symlink entry was written out as a regular file whose
    /// contents were the target path — a silently corrupt install. It must be
    /// skipped, matching the tar path, and must not leave a decoy file behind.
    #[cfg(unix)]
    #[test]
    fn test_extract_zip_skips_symlink_entries() {
        use std::io::Write;

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("pkg.zip");
        let extract_dir = temp.path().join("out");

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let plain = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
            zip.start_file("pkg/lib/libfoo.so.1", plain).unwrap();
            zip.write_all(ELF_STUB).unwrap();
            // Written with the zip crate's own symlink API, so this is exactly
            // the encoding a real Unix producer emits for
            // `libfoo.so -> libfoo.so.1`. (`unix_permissions` cannot express
            // it: the crate masks the mode to 0o777, dropping S_IFLNK.)
            zip.add_symlink("pkg/lib/libfoo.so", "libfoo.so.1", plain)
                .unwrap();
            zip.finish().unwrap();
        }
        std::fs::write(&archive_path, buf.into_inner()).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        assert!(extract_dir.join("lib/libfoo.so.1").exists());
        let decoy = extract_dir.join("lib/libfoo.so");
        assert!(
            !decoy.exists() && decoy.symlink_metadata().is_err(),
            "the link must be skipped outright, not written as a file containing \
             its target path"
        );
    }

    /// A traversing symlink is the case that makes materialising links unsafe:
    /// it can redirect a *later* entry's write outside the target directory,
    /// which validating the link target at creation time would not prevent.
    #[cfg(unix)]
    #[test]
    fn test_extract_zip_skips_traversing_symlink() {
        use std::io::Write;

        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("evil.zip");
        let extract_dir = temp.path().join("out");

        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let plain = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
            zip.start_file("pkg/hpm.toml", plain).unwrap();
            zip.write_all(b"[package]").unwrap();
            zip.add_symlink("pkg/escape", "/etc", plain).unwrap();
            zip.finish().unwrap();
        }
        std::fs::write(&archive_path, buf.into_inner()).unwrap();

        extract_archive_sync(&archive_path, &extract_dir).unwrap();

        let escape = extract_dir.join("escape");
        assert!(escape.symlink_metadata().is_err(), "no link may be created");
        assert!(
            extract_dir.join("hpm.toml").exists(),
            "other entries still extract"
        );
    }

    #[test]
    fn test_find_hpackage_layout_detection() {
        // Positive: one root json + everything under the matching folder.
        let names = vec![
            "tumblerig.json".to_string(),
            "tumblerig/hpm.toml".to_string(),
            "tumblerig/otls/a.hda".to_string(),
        ];
        assert_eq!(
            find_hpackage_layout(&names),
            Some((PathBuf::from("tumblerig"), "tumblerig.json".to_string()))
        );

        // Root entry that isn't the json: legacy flat archive, no match.
        let flat = vec![
            "tumblerig.json".to_string(),
            "hpm.toml".to_string(),
            "otls/a.hda".to_string(),
        ];
        assert_eq!(find_hpackage_layout(&flat), None);

        // Json whose stem doesn't match the content folder: no match.
        let mismatched = vec!["other.json".to_string(), "tumblerig/hpm.toml".to_string()];
        assert_eq!(find_hpackage_layout(&mismatched), None);

        // Two root jsons: ambiguous, no match.
        let two = vec![
            "a.json".to_string(),
            "b.json".to_string(),
            "a/f".to_string(),
        ];
        assert_eq!(find_hpackage_layout(&two), None);

        // Git-style single root dir (no root json): handled by the
        // common-root-prefix path instead.
        let git = vec!["pkg-1.0/hpm.toml".to_string()];
        assert_eq!(find_hpackage_layout(&git), None);
    }

    mod layout_model {
        use super::*;
        use proptest::prelude::*;

        /// An entry: a root component, and below it either nothing (a
        /// root-level file), the directory itself (`root/`), or a file path.
        fn entry() -> impl Strategy<Value = String> {
            let root = prop::sample::select(vec!["a", "ab", "pkg", "pkg-1.0", "b"]);
            let below = prop_oneof![
                Just(None),
                Just(Some(String::new())),
                "[a-z]{1,4}(/[a-z]{1,4}){0,2}".prop_map(Some),
            ];
            (root, below).prop_map(|(root, below)| match below {
                None => root.to_string(),
                Some(rest) => format!("{root}/{rest}"),
            })
        }

        proptest! {
            /// The common root is stripped exactly when every entry lies
            /// under one root directory, compared component by component.
            /// Model: split each name at its first `/`.
            #[test]
            fn common_root_matches_the_component_model(names in prop::collection::vec(entry(), 1..6)) {
                let model = {
                    let firsts: Option<Vec<&str>> =
                        names.iter().map(|n| n.split_once('/').map(|(f, _)| f)).collect();
                    firsts.and_then(|f| {
                        let r = f[0];
                        f.iter().all(|x| *x == r).then(|| PathBuf::from(r))
                    })
                };
                prop_assert_eq!(resolve_archive_layout(&names).strip_prefix, model);
            }
        }
    }

    /// A root file whose name starts the same as a directory beside it is
    /// not a common root: both are extracted. String-prefix matching took
    /// `a` as the root of `ab/` and dropped the file `a`.
    #[test]
    fn a_root_file_sharing_a_prefix_with_a_directory_is_kept() {
        let temp = TempDir::new().unwrap();
        let archive_path = temp.path().join("p.zip");
        {
            use std::io::Write;
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("a", opts).unwrap();
            zip.write_all(b"root file").unwrap();
            zip.start_file("ab/hpm.toml", opts).unwrap();
            zip.write_all(b"[package]").unwrap();
            zip.finish().unwrap();
        }
        let out = temp.path().join("out");
        extract_archive_sync(&archive_path, &out).unwrap();
        assert_eq!(std::fs::read(out.join("a")).unwrap(), b"root file");
        assert!(out.join("ab/hpm.toml").is_file());
    }
}
