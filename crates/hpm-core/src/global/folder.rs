//! Telling packages folders apart: which spellings name the same folder.
//!
//! A folder install's ledger is keyed by its folder, so two spellings of
//! one folder (`P:\studio\packages` and `p:/Studio/Packages/`, a symlink
//! and its target) must give one key. Otherwise each would get a ledger of
//! its own, both would write the same `hpm-*.json` file, and a remove
//! through one would delete the file the other still records.
//!
//! The key is the folder's canonical path where the folder (or its nearest
//! existing parent) can be resolved, and its lexically normalized absolute
//! path past that point. On Windows it is case-folded, as NTFS is.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use hpm_package::IoOp;

/// `dir` made absolute (against the current directory) and normalized
/// lexically: `.` dropped, `..` taken back, trailing separators gone.
/// Nothing on disk is consulted.
pub fn absolute_folder(dir: &Path) -> Result<PathBuf, IoOp> {
    let abs =
        std::path::absolute(dir).map_err(|e| IoOp::wrap("resolve packages folder", dir, e))?;
    let mut out = PathBuf::new();
    for component in abs.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

/// The folder `dir` names, resolved on disk as far as it exists: symlinks,
/// 8.3 short names, letter case and mapped drives all come out one way.
/// The part that does not exist yet is appended as written, so the result
/// is the same before and after an add creates the folder.
pub fn resolved_folder(dir: &Path) -> Result<PathBuf, IoOp> {
    let abs = absolute_folder(dir)?;
    let mut existing = abs.as_path();
    let mut tail: Vec<OsString> = Vec::new();
    loop {
        if let Ok(canonical) = std::fs::canonicalize(existing) {
            let mut resolved = without_verbatim_prefix(canonical);
            for name in tail.iter().rev() {
                resolved.push(name);
            }
            return Ok(resolved);
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name.to_os_string());
                existing = parent;
            }
            // Not even the root resolves (an unplugged drive): the lexical
            // path is the best there is.
            _ => return Ok(abs),
        }
    }
}

/// The identity of the folder `dir` names: equal for every spelling of one
/// folder that [`resolved_folder`] can see through.
pub fn folder_key(dir: &Path) -> Result<String, IoOp> {
    Ok(key_of(&resolved_folder(dir)?))
}

/// Whether `a` and `b` name the same packages folder. A folder that cannot
/// be made absolute matches nothing.
pub fn same_folder(a: &Path, b: &Path) -> bool {
    match (folder_key(a), folder_key(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn key_of(resolved: &Path) -> String {
    let raw = resolved.to_string_lossy();
    if cfg!(windows) {
        let folded = raw.replace('/', "\\").to_lowercase();
        // `C:\` keeps its separator; `C:\x\` does not.
        if folded.len() > 3 {
            folded.trim_end_matches('\\').to_string()
        } else {
            folded
        }
    } else if raw.len() > 1 {
        raw.trim_end_matches('/').to_string()
    } else {
        raw.into_owned()
    }
}

/// `\\?\C:\x` as `C:\x` and `\\?\UNC\server\share` as `\\server\share`:
/// what `canonicalize` returns on Windows, in the form people and Houdini
/// write. Other paths pass through.
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path;
    };
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    if let Some(rest) = raw.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return PathBuf::from(rest);
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn spellings_of_one_folder_share_a_key() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("packages");
        std::fs::create_dir_all(&dir).unwrap();
        let key = folder_key(&dir).unwrap();
        assert_eq!(folder_key(&dir.join(".")).unwrap(), key);
        assert_eq!(folder_key(&dir.join("x").join("..")).unwrap(), key);
        let mut trailing = dir.clone().into_os_string();
        trailing.push(std::path::MAIN_SEPARATOR_STR);
        assert_eq!(folder_key(Path::new(&trailing)).unwrap(), key);
        if cfg!(windows) {
            let upper = dir.to_string_lossy().to_uppercase().replace('\\', "/");
            assert_eq!(folder_key(Path::new(&upper)).unwrap(), key);
        }
    }

    /// An add creates the folder: the key must not change when it does.
    #[test]
    fn the_key_is_the_same_before_and_after_the_folder_exists() {
        let tmp = TempDir::new().unwrap();
        let dir = tmp.path().join("studio").join("packages");
        let before = folder_key(&dir).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(folder_key(&dir).unwrap(), before);
    }

    #[test]
    fn different_folders_have_different_keys() {
        let tmp = TempDir::new().unwrap();
        assert!(!same_folder(&tmp.path().join("a"), &tmp.path().join("b")));
        assert!(same_folder(&tmp.path().join("a"), &tmp.path().join("a")));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_and_its_target_are_one_folder() {
        let tmp = TempDir::new().unwrap();
        let real = tmp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(same_folder(&real, &link));
    }

    #[test]
    fn verbatim_prefixes_are_dropped() {
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(r"\\?\C:\x\y")),
            PathBuf::from(r"C:\x\y")
        );
        assert_eq!(
            without_verbatim_prefix(PathBuf::from(r"\\?\UNC\srv\share\p")),
            PathBuf::from(r"\\srv\share\p")
        );
        assert_eq!(
            without_verbatim_prefix(PathBuf::from("/home/u")),
            PathBuf::from("/home/u")
        );
    }
}
