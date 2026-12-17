//! `hpm global` — install packages into Houdini's user preferences.
//!
//! A global install loads in every session of one Houdini version, with no
//! project and no launcher wiring:
//!
//! ```bash
//! hpm global add studio/utility-nodes --houdini 21.0
//! hpm global list --houdini 21.0
//! hpm global remove studio/utility-nodes --houdini 21.0
//! ```
//!
//! `--folder <DIR>` puts the manifests into a packages folder of the user's
//! choosing instead (a studio folder on `HOUDINI_PACKAGE_DIR`), with a
//! ledger of its own; `add` still takes `--houdini` for the versions that
//! fit.
//!
//! `add` also installs the packages the package requires, each with its own
//! manifest; `remove` takes those away again once nothing installed globally
//! requires them, and refuses to remove a package another one requires.
//!
//! Unlike a project install, the target directory is not hpm's. Nothing here
//! scans Houdini's packages directory to decide what to delete — removal is
//! driven off the ledger and touches only files hpm recorded writing.

use crate::console::Console;
use anyhow::{Context, Result};
use console::style;
use hpm_config::Config;
use hpm_core::global::{self, GlobalPlace};
use hpm_core::houdini_prefs::HoudiniVersion;
use hpm_core::registry::RegistrySet;
use hpm_core::{ArchiveFetcher, StorageManager};
use hpm_package::PackagePath;
use std::path::{Path, PathBuf};

/// Where `list` and `remove` look: the folder when one is given, else
/// Houdini's user packages folder for the version.
pub fn place(houdini: Option<HoudiniVersion>, folder: Option<PathBuf>) -> Result<GlobalPlace> {
    match (folder, houdini) {
        (Some(folder), _) => Ok(GlobalPlace::Folder(folder)),
        (None, Some(houdini)) => Ok(GlobalPlace::UserPrefs(houdini)),
        (None, None) => anyhow::bail!("Give --houdini <X.Y> or --folder <DIR>."),
    }
}

/// `--houdini 21.0` or `--folder <DIR>`, for a hint that repeats the flags.
fn place_flags(place: &GlobalPlace) -> String {
    match place {
        GlobalPlace::UserPrefs(version) => format!("--houdini {version}"),
        GlobalPlace::Folder(dir) => format!("--folder {}", dir.display()),
    }
}

/// Split `creator/slug@version` into its parts. A bare name resolves to the
/// highest non-yanked version, matching `hpm add`.
fn parse_spec(spec: &str) -> (&str, &str) {
    let (name, version) = hpm_package::split_name_version(spec);
    (name, version.unwrap_or("*"))
}

fn parse_package(name: &str) -> Result<PackagePath> {
    PackagePath::new(name).with_context(|| {
        format!("'{name}' is not a package identifier. Use the scoped 'creator/slug' form.")
    })
}

pub async fn add_package(
    config: &Config,
    spec: &str,
    version: HoudiniVersion,
    folder: Option<&Path>,
    registry: Option<&str>,
    console: &mut Console,
) -> Result<()> {
    let (name, version_req) = parse_spec(spec);
    parse_package(name)?;

    let storage = StorageManager::new(config.storage.clone())?;
    let fetcher = ArchiveFetcher::for_storage(&config.storage)?;
    let registries = RegistrySet::from_config(config)?;

    let added = match folder {
        Some(dir) => {
            global::add_to_folder(
                config,
                &storage,
                &fetcher,
                &registries,
                dir,
                version,
                name,
                version_req,
                registry,
            )
            .await?
        }
        None => {
            global::add(
                config,
                &storage,
                &fetcher,
                &registries,
                version,
                name,
                version_req,
                registry,
            )
            .await?
        }
    };
    let installed = &added.package;

    let place = match folder {
        Some(dir) => format!(
            "into {} for Houdini {}",
            global::absolute_folder(dir)?.display(),
            version
        ),
        None => format!("for Houdini {version}"),
    };
    console.success(format!(
        "Installed {} {} {place}",
        style(&installed.package).cyan().bold(),
        installed.version,
    ));
    console.status(format!(
        "  manifest: {}",
        style(installed.manifest_path.display()).dim()
    ));
    for dep in &added.dependencies {
        let how = match dep.previous_version.as_deref() {
            None => "required".to_string(),
            Some(previous) if previous == dep.install.version => {
                "required; manifest restored".to_string()
            }
            Some(previous) => format!("required; was {previous}"),
        };
        console.status(format!(
            "  also installed {} {} ({how})",
            style(&dep.install.package).cyan(),
            dep.install.version,
        ));
    }
    for gone in &added.removed {
        console.status(format!(
            "  removed {} {}: no global install requires it any more",
            style(&gone.package).cyan(),
            gone.version,
        ));
    }
    if folder.is_some() {
        console.status(format!(
            "  loads in Houdini {version} sessions that have this folder on HOUDINI_PACKAGE_DIR"
        ));
    } else {
        console.status(format!(
            "  loads in every Houdini {version} session; no project needed"
        ));
    }
    Ok(())
}

pub async fn list_packages(
    config: &Config,
    place: &GlobalPlace,
    console: &mut Console,
) -> Result<()> {
    let home = &config.storage.home_dir;
    let (installs, place) = match place {
        GlobalPlace::UserPrefs(version) => (global::list(home, *version)?, place.clone()),
        GlobalPlace::Folder(dir) => (
            global::list_folder(home, dir)?,
            GlobalPlace::Folder(global::absolute_folder(dir)?),
        ),
    };

    if installs.is_empty() {
        console.stdout(
            style(format!("Nothing installed globally {place}."))
                .dim()
                .to_string(),
        );
        console.status("");
        console.status("Install one with:");
        let flags = match &place {
            GlobalPlace::UserPrefs(_) => place_flags(&place),
            GlobalPlace::Folder(_) => format!("--houdini <X.Y> {}", place_flags(&place)),
        };
        console.status(format!(
            "  {} {} {}",
            style("hpm global add").cyan(),
            style("<creator/slug>").dim(),
            style(flags).dim()
        ));
        return Ok(());
    }

    let label = match &place {
        GlobalPlace::UserPrefs(_) => format!("installed {place}"),
        GlobalPlace::Folder(dir) => format!("installed in {}", dir.display()),
    };
    console.stdout(format!(
        "{} {label}:",
        style(format!("{} package(s)", installs.len())).bold(),
    ));
    console.stdout("");

    for install in &installs {
        // A package nobody asked for by name says what it is there for.
        let why = if install.explicit {
            String::new()
        } else {
            format!(
                " {}",
                style(format!(
                    "(dependency of {})",
                    install.required_by.join(", ")
                ))
                .dim()
            )
        };
        console.stdout(format!(
            "  {} {} {}{why}",
            style("*").dim(),
            style(&install.package).cyan().bold(),
            style(&install.version).dim()
        ));
        if let Some(registry) = &install.registry {
            console.stdout(format!("    registry: {}", style(registry).dim()));
        }
        // The ledger says hpm wrote this file; if it is gone, something
        // outside hpm removed it and the package is no longer loading.
        if !install.manifest_present {
            console.stdout(format!(
                "    {}",
                style(format!(
                    "manifest missing at {} — re-run `hpm global add` to restore",
                    install.manifest_path.display()
                ))
                .yellow()
            ));
        }
    }

    Ok(())
}

pub async fn remove_package(
    config: &Config,
    name: &str,
    place: &GlobalPlace,
    console: &mut Console,
) -> Result<()> {
    let package = parse_package(name)?;

    let home = &config.storage.home_dir;
    let (removed, from) = match place {
        GlobalPlace::UserPrefs(version) => (
            global::remove(home, *version, &package)?,
            format!("Houdini {version}"),
        ),
        GlobalPlace::Folder(dir) => (
            global::remove_from_folder(home, dir, &package)?,
            global::absolute_folder(dir)?.display().to_string(),
        ),
    };

    console.success(format!(
        "Removed {} from {from}",
        style(package.as_str()).cyan().bold(),
    ));
    console.status(format!(
        "  deleted: {}",
        style(removed.manifest_path.display()).dim()
    ));
    for dep in &removed.dependencies {
        console.status(format!(
            "  also removed {} {}: nothing installed globally requires it any more",
            style(&dep.package).cyan(),
            dep.version,
        ));
    }
    console.status(format!(
        "  {}",
        style("package files remain in the store; run `hpm clean` to reclaim space").dim()
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_name_resolves_to_any_version() {
        assert_eq!(parse_spec("acme/tools"), ("acme/tools", "*"));
    }

    #[test]
    fn pinned_version_is_split_off() {
        assert_eq!(parse_spec("acme/tools@1.2.3"), ("acme/tools", "1.2.3"));
    }

    /// A trailing `@` is a typo, not a request for an empty version — treat
    /// it as unpinned rather than trying to resolve version "".
    #[test]
    fn trailing_at_is_treated_as_unpinned() {
        assert_eq!(parse_spec("acme/tools@"), ("acme/tools@", "*"));
    }

    #[test]
    fn a_folder_wins_over_a_version_and_one_of_them_is_needed() {
        let v = HoudiniVersion::parse("21.0").unwrap();
        assert_eq!(
            place(Some(v), Some(PathBuf::from("/studio"))).unwrap(),
            GlobalPlace::Folder(PathBuf::from("/studio"))
        );
        assert_eq!(place(Some(v), None).unwrap(), GlobalPlace::UserPrefs(v));
        assert!(place(None, None).is_err());
    }

    #[test]
    fn unscoped_names_are_rejected() {
        assert!(parse_package("tools").is_err());
        assert!(parse_package("acme/tools").is_ok());
    }
}
