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
use hpm_core::global;
use hpm_core::houdini_prefs::HoudiniVersion;
use hpm_core::registry::RegistrySet;
use hpm_core::{ArchiveFetcher, StorageManager};
use hpm_package::PackagePath;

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
    registry: Option<&str>,
    console: &mut Console,
) -> Result<()> {
    let (name, version_req) = parse_spec(spec);
    parse_package(name)?;

    let storage = StorageManager::new(config.storage.clone())?;
    let fetcher = ArchiveFetcher::for_storage(&config.storage)?;
    let registries = RegistrySet::from_config(config)?;

    let added = global::add(
        config,
        &storage,
        &fetcher,
        &registries,
        version,
        name,
        version_req,
        registry,
    )
    .await?;
    let installed = &added.package;

    console.success(format!(
        "Installed {} {} for Houdini {}",
        style(&installed.package).cyan().bold(),
        installed.version,
        version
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
    console.status(format!(
        "  loads in every Houdini {} session; no project needed",
        version
    ));
    Ok(())
}

pub async fn list_packages(
    config: &Config,
    version: HoudiniVersion,
    console: &mut Console,
) -> Result<()> {
    let installs = global::list(&config.storage.home_dir, version)?;

    if installs.is_empty() {
        console.stdout(
            style(format!(
                "Nothing installed globally for Houdini {}.",
                version
            ))
            .dim()
            .to_string(),
        );
        console.status("");
        console.status("Install one with:");
        console.status(format!(
            "  {} {} {}",
            style("hpm global add").cyan(),
            style("<creator/slug>").dim(),
            style(format!("--houdini {}", version)).dim()
        ));
        return Ok(());
    }

    console.stdout(format!(
        "{} installed for Houdini {}:",
        style(format!("{} package(s)", installs.len())).bold(),
        version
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
    version: HoudiniVersion,
    console: &mut Console,
) -> Result<()> {
    let package = parse_package(name)?;

    let removed = global::remove(&config.storage.home_dir, version, &package)?;

    console.success(format!(
        "Removed {} from Houdini {}",
        style(package.as_str()).cyan().bold(),
        version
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
    fn unscoped_names_are_rejected() {
        assert!(parse_package("tools").is_err());
        assert!(parse_package("acme/tools").is_ok());
    }
}
