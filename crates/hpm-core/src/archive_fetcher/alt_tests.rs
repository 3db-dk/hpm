//! A registry entry's `alt` archive: the fetcher downloads it instead of the
//! zip, falls back to the zip only when that download fails, and never when
//! the bytes that arrived are wrong.

use super::{ArchiveFetcher, FetchError};
use crate::package_source::PackageSource;
use crate::registry::AltArchive;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

/// The zip and the solid archive of one small package, with their SHA-256s.
pub(crate) struct Builds {
    pub zip: Vec<u8>,
    pub zip_sha: String,
    pub zst: Vec<u8>,
    pub zst_sha: String,
}

/// Pack `acme/tool@1.0.0` both ways.
pub(crate) fn pack_both(dir: &Path) -> Builds {
    let pkg = dir.join("src");
    std::fs::create_dir_all(pkg.join("otls")).unwrap();
    std::fs::write(pkg.join("otls/a.hda"), "tool ".repeat(500)).unwrap();
    std::fs::write(
        pkg.join("hpm.toml"),
        "[package]\npath = \"acme/tool\"\nname = \"tool\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let out = dir.join("out");
    let pack = |kind| {
        let result = crate::packer::pack_as(
            kind,
            &pkg,
            "tool",
            "1.0.0",
            &out,
            None,
            None,
            &hpm_package::StageConfig::default(),
            crate::packer::ArchiveLayout::default(),
        )
        .unwrap();
        (
            std::fs::read(&result.archive_path).unwrap(),
            result.checksum,
        )
    };
    let (zip, zip_sha) = pack(crate::packer::ArchiveKind::Zip);
    let (zst, zst_sha) = pack(crate::packer::ArchiveKind::TarZst);
    Builds {
        zip,
        zip_sha,
        zst,
        zst_sha,
    }
}

/// A loopback server answering each path from `routes` (status, body), 404
/// for anything else. Returns its base URL and the paths requested, in
/// order.
pub(crate) async fn serve(
    routes: HashMap<&'static str, (u16, Vec<u8>)>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let requested = Arc::new(Mutex::new(Vec::new()));
    let routes = Arc::new(routes);
    let seen = requested.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (routes, seen) = (routes.clone(), seen.clone());
            tokio::spawn(async move {
                let mut buf = [0u8; 2048];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                seen.lock().unwrap().push(path.clone());
                let (status, body) = routes
                    .get(path.as_str())
                    .cloned()
                    .unwrap_or((404, b"not found".to_vec()));
                let head = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (base, requested)
}

/// A URL on this machine nothing listens on.
async fn unreachable_url() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!(
        "http://{}/tool-1.0.0.tar.zst",
        listener.local_addr().unwrap()
    );
    drop(listener);
    url
}

pub(crate) fn tar_zst_alt(url: String, sha: &str) -> AltArchive {
    AltArchive {
        fmt: "tar.zst".to_string(),
        dl: url,
        cksum: Some(format!("sha256:{sha}")),
        sig: None,
        kid: None,
        size: None,
    }
}

fn source(zip_url: String, zip_sha: &str, alt: AltArchive) -> PackageSource {
    PackageSource::url(zip_url, "1.0.0")
        .unwrap()
        .with_registry_checksum(Some(zip_sha))
        .unwrap()
        .with_registry_alternates(&[alt])
}

fn fetcher(temp: &TempDir, name: &str) -> (ArchiveFetcher, PathBuf, PathBuf) {
    let cache = temp.path().join(name).join("cache");
    let staging = temp.path().join(name).join("fetch");
    let fetcher = ArchiveFetcher::new(cache.clone(), staging.clone()).unwrap();
    (fetcher, cache, staging)
}

fn requested(log: &Arc<Mutex<Vec<String>>>) -> Vec<String> {
    log.lock().unwrap().clone()
}

/// The tree checksum of the zip alone, the value a lock written from the
/// zip records.
async fn zip_tree_checksum(temp: &TempDir, builds: &Builds) -> String {
    let (base, _) = serve(HashMap::from([(
        "/tool-1.0.0.zip",
        (200, builds.zip.clone()),
    )]))
    .await;
    let (fetcher, _, _) = fetcher(temp, "zip-only");
    let source = PackageSource::url(format!("{base}/tool-1.0.0.zip"), "1.0.0")
        .unwrap()
        .with_registry_checksum(Some(&builds.zip_sha))
        .unwrap();
    fetcher.fetch(&source, "acme/tool").await.unwrap().checksum
}

/// With an alternate on offer only the alternate is downloaded, and it
/// installs exactly the zip's tree, so the lock checksum is the same either
/// way. A zip left in the cache under the primary name is not mistaken for
/// it.
#[tokio::test]
async fn the_alternate_is_downloaded_instead_of_the_zip() {
    let temp = TempDir::new().unwrap();
    let builds = pack_both(temp.path());
    let (base, log) = serve(HashMap::from([
        ("/tool-1.0.0.zip", (200, builds.zip.clone())),
        ("/tool-1.0.0.tar.zst", (200, builds.zst.clone())),
    ]))
    .await;
    let (fetcher, cache, staging) = fetcher(&temp, "alt");
    std::fs::write(cache.join("acme-tool-1.0.0"), b"some other archive").unwrap();

    let source = source(
        format!("{base}/tool-1.0.0.zip"),
        &builds.zip_sha,
        tar_zst_alt(format!("{base}/tool-1.0.0.tar.zst"), &builds.zst_sha),
    );
    let result = fetcher.fetch(&source, "acme/tool").await.unwrap();

    assert_eq!(requested(&log), ["/tool-1.0.0.tar.zst"]);
    assert!(!result.from_cache);
    assert!(result.package_path.starts_with(&staging));
    assert!(result.package_path.join("otls/a.hda").is_file());
    assert_eq!(result.checksum, zip_tree_checksum(&temp, &builds).await);
}

/// An alternate the server does not have (404) falls back to the zip.
#[tokio::test]
async fn a_missing_alternate_falls_back_to_the_zip() {
    let temp = TempDir::new().unwrap();
    let builds = pack_both(temp.path());
    let (base, log) = serve(HashMap::from([(
        "/tool-1.0.0.zip",
        (200, builds.zip.clone()),
    )]))
    .await;
    let (fetcher, _, _) = fetcher(&temp, "alt");

    let source = source(
        format!("{base}/tool-1.0.0.zip"),
        &builds.zip_sha,
        tar_zst_alt(format!("{base}/tool-1.0.0.tar.zst"), &builds.zst_sha),
    );
    let result = fetcher.fetch(&source, "acme/tool").await.unwrap();

    assert_eq!(requested(&log), ["/tool-1.0.0.tar.zst", "/tool-1.0.0.zip"]);
    assert!(result.package_path.join("otls/a.hda").is_file());
    assert_eq!(result.checksum, zip_tree_checksum(&temp, &builds).await);
}

/// An alternate host that cannot be reached (a network error, not an HTTP
/// status) falls back to the zip too.
#[tokio::test]
async fn an_unreachable_alternate_falls_back_to_the_zip() {
    let temp = TempDir::new().unwrap();
    let builds = pack_both(temp.path());
    let (base, log) = serve(HashMap::from([(
        "/tool-1.0.0.zip",
        (200, builds.zip.clone()),
    )]))
    .await;
    let (fetcher, _, _) = fetcher(&temp, "alt");

    let source = source(
        format!("{base}/tool-1.0.0.zip"),
        &builds.zip_sha,
        tar_zst_alt(unreachable_url().await, &builds.zst_sha),
    );
    let result = fetcher.fetch(&source, "acme/tool").await.unwrap();

    assert_eq!(requested(&log), ["/tool-1.0.0.zip"]);
    assert!(result.package_path.join("otls/a.hda").is_file());
}

/// An alternate whose bytes do not match its checksum is an integrity
/// error: the fetch fails, nothing is extracted, the bad download is not
/// kept, and the zip is never tried.
#[tokio::test]
async fn an_alternate_with_the_wrong_checksum_fails_without_falling_back() {
    let temp = TempDir::new().unwrap();
    let builds = pack_both(temp.path());
    let mut tampered = builds.zst.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xFF;
    let (base, log) = serve(HashMap::from([
        ("/tool-1.0.0.zip", (200, builds.zip.clone())),
        ("/tool-1.0.0.tar.zst", (200, tampered)),
    ]))
    .await;
    let (fetcher, cache, staging) = fetcher(&temp, "alt");

    let source = source(
        format!("{base}/tool-1.0.0.zip"),
        &builds.zip_sha,
        tar_zst_alt(format!("{base}/tool-1.0.0.tar.zst"), &builds.zst_sha),
    );
    let err = fetcher.fetch(&source, "acme/tool").await.unwrap_err();

    assert!(
        matches!(&err, FetchError::ChecksumMismatch { expected, .. } if *expected == builds.zst_sha),
        "{err:?}"
    );
    assert_eq!(requested(&log), ["/tool-1.0.0.tar.zst"]);
    assert_eq!(std::fs::read_dir(&staging).unwrap().count(), 0);
    assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
}

/// An alternate that verifies but will not extract fails too: the registry
/// vouched for those bytes, so the zip is not tried behind its back.
#[tokio::test]
async fn an_alternate_that_will_not_extract_fails_without_falling_back() {
    let temp = TempDir::new().unwrap();
    let builds = pack_both(temp.path());
    let garbage = b"not an archive at all".to_vec();
    let garbage_sha = crate::digest::sha256_bytes(&garbage);
    let (base, log) = serve(HashMap::from([
        ("/tool-1.0.0.zip", (200, builds.zip.clone())),
        ("/tool-1.0.0.tar.zst", (200, garbage)),
    ]))
    .await;
    let (fetcher, _, _) = fetcher(&temp, "alt");

    let source = source(
        format!("{base}/tool-1.0.0.zip"),
        &builds.zip_sha,
        tar_zst_alt(format!("{base}/tool-1.0.0.tar.zst"), &garbage_sha),
    );
    let err = fetcher.fetch(&source, "acme/tool").await.unwrap_err();

    assert!(matches!(err, FetchError::ExtractionError(_)), "{err:?}");
    assert_eq!(requested(&log), ["/tool-1.0.0.tar.zst"]);
}

/// Which errors count as "the download failed".
#[test]
fn only_download_failures_fall_back() {
    assert!(
        FetchError::DownloadFailed {
            status: 404,
            message: String::new()
        }
        .is_download_failure()
    );
    for not in [
        FetchError::ChecksumMismatch {
            expected: "a".into(),
            actual: "b".into(),
        },
        FetchError::ExtractionError("bad".into()),
        FetchError::WriteError(std::io::Error::other("disk full")),
    ] {
        assert!(!not.is_download_failure(), "{not:?}");
    }
}
