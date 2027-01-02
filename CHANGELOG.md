# Changelog

All notable changes to HPM (Houdini Package Manager) will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- **Per-operator node thumbnails.** `[[operators]]` entries accept an optional
  `thumbnail` — a package-relative path to an SVG shipped inside the package
  (e.g. `thumbnails/studio--rbd_configure--2.0.svg`). `hpm pack --json` emits it
  as `thumbnail` on the operator's asset (omitted when absent), so a registry
  can show a node thumbnail per operator. The path must be relative,
  `/`-separated and free of `..` components (checked at manifest validation),
  and `hpm pack` checks it against the produced archive like `source`: a
  warning by default, a hard error (archive removed) under `--verify-assets`.
- `hpm pack`, `hpm build`, `hpm check` and dev copies of path dependencies now
  warn about each linked folder (symlink or Windows junction) and broken link
  they leave out. Linked folders are still not followed; add one to the ignore
  rules or `[stage].exclude` to silence its warning.
- For applications that embed hpm: `InstallOutcome::skipped_links` lists them
  for each synced dev copy, and `packer::stage_to_dir_report` returns them for
  a staged directory.

## [0.50.1] - 2026-12-30

### Changed

- Repository maintenance and contributor tooling: added local verification
  scripts (`scripts/check.sh` and `scripts/check.ps1`) and review guidelines
  (`REVIEW.md` and `CODEOWNERS`). No changes to the `hpm` CLI or libraries.

## [0.50.0] - 2026-12-18

### Added

- `hpm global add|list|remove --folder <DIR>` installs into a packages
  folder you choose, such as a studio folder on `HOUDINI_PACKAGE_DIR`,
  instead of Houdini's user preferences. Each folder has its own ledger, so
  two folders for one Houdini version are two separate sets, and
  `hpm clean` keeps the packages they use. `--houdini` still picks the
  versions that fit; a folder holds one Houdini version's set.
- For applications that embed hpm: `global::add_to_folder`,
  `global::list_folder`, `global::remove_from_folder`, `global::folders`
  (each chosen folder with the manifest files hpm wrote there) and
  `global::same_folder`.

### Changed

- `GlobalError::NotInstalled`, `StillRequired` and `Unsatisfiable` carry a
  `place` (`GlobalPlace`: a Houdini version or a folder) instead of a
  Houdini version; `Unsatisfiable`'s `source` is boxed.

## [0.49.1] - 2026-12-17

### Added

- `PackageSource::expected_download_size()`: the size the registry states
  for the alternate archive hpm will download, so an application that
  embeds hpm can show the download size before it starts.

## [0.49.0] - 2026-12-17

### Added

- Experimental: `hpm pack --solid` (hidden flag) also writes a solid
  `.tar.zst` next to the zip, and hpm can install it.
- A registry entry may offer the same build as a smaller archive in an
  `alt` list (for example a solid `.tar.zst`). hpm downloads the first one
  it can read instead of `dl`, and downloads `dl` when that fails; an
  alternate whose checksum does not match fails the install. `hpm.lock`
  still records `dl`.

## [0.48.1] - 2026-12-13

### Security

- `serde_json` 1.0.157 (`RUSTSEC-2026-0649`, `RUSTSEC-2026-0650`,
  `RUSTSEC-2026-0659`) and `serde` / `serde_core` / `serde_derive` 1.0.230
  (1.0.229 was yanked). 0.48.0 was tagged but never published: the
  `cargo-deny` check stopped its release.

## [0.48.0] - 2026-12-13

### Added

- Download progress for applications that embed hpm.
  `ProjectManager::with_download_progress` (and
  `ArchiveFetcher::with_progress`) take a callback that is told, for each
  package archive a sync downloads, the package, the bytes received so far
  and the archive's size when the server sends one. Packages already
  installed or in the download cache report nothing.

## [0.47.1] - 2026-12-04

### Security

- curve25519-dalek 5.1.0, for RUSTSEC-2026-0620 (a scalar multiplication
  bug in its AVX-512 backend), and pin-project-lite 0.2.19 (0.2.17 was
  yanked). 0.47.0 was tagged but never published: this check stopped its
  release.

## [0.47.0] - 2026-12-04

### Fixed

- `hpm global add` installed only the package named, not the packages it
  requires, so Houdini loaded a package whose requirements were missing. It
  now installs those too, and what they require, each as a global install
  of its own: its own manifest, its Houdini compatibility checked, its
  Python dependencies set up. Versions are chosen the way `hpm install`
  chooses a project's, together with what is already installed globally for
  that Houdini version. A required package installed at a version that
  meets the requirement is kept; one installed at a version that does not
  moves up to the newest version that does, provided every other global
  install's requirements still hold. When no set of versions fits, or a
  package of the set does not support that Houdini version, the add fails
  before anything is written and says which requirement cannot be met.

### Changed

- `hpm global remove` refuses to remove a package another global install
  requires, and names the packages that require it. Removing a package also
  removes the packages that were installed only because something required
  them, once nothing installed globally requires them any more.
  `hpm global list` marks those packages with what requires them, as in
  `(dependency of acme/rock-tools)`.
- The global ledger now records which packages were added by name and which
  packages require each one. A ledger written by an earlier hpm loads with
  every package in it counted as added by name, so those packages are only
  removed when you remove them by name.
- For applications embedding hpm: `global::add` returns a `GlobalAdd` (the
  package's `GlobalInstall`, the required packages it installed or moved,
  and the packages it removed because nothing requires them any more)
  instead of a `GlobalInstall`, and `global::remove` returns a
  `GlobalRemove` (the manifest path and the required packages removed with
  it) instead of the manifest path. `GlobalInstall` and
  `global::ledger::GlobalEntry` gain `explicit` and `required_by`.
  `GlobalError` gains `InvalidName`, `Unsatisfiable`, `UnknownRequirements`
  and `StillRequired`. `global::resolve_entry` and `global::write_install`
  are removed: they installed a single package without what it requires;
  use `global::add`.

## [0.46.0] - 2026-11-24

### Added

- `ProjectManager::project_root()` returns the project directory a manager
  was built for, so an embedder no longer has to carry it alongside.

## [0.45.2] - 2026-11-24

### Fixed

- On Windows, the cleanup that runs after a sync could move a dev copy aside
  while a project still pointed at it, so Houdini found the package's files
  missing until the next sync put the copy back. The cleanup now decides
  again, with a fresh look at who uses the copy, right before moving it,
  and on Windows it reads a usage record or Houdini package file that
  appears missing again before treating the claim as gone.

## [0.45.1] - 2026-11-24

### Fixed

- A sync installed required packages that an application embedding hpm
  had deliberately left out of the project (switched off by the user, or
  not available to the account), loaded them into Houdini, and looked them
  up in a registry, which failed an offline launch that worked before
  0.45.0. `SyncOptions` gains `excluded`: the sync neither installs nor
  requires those packages unless the manifest lists them.
  `registry::closure::select_closed` no longer chooses an excluded package
  offered as supplied, and `select_keeping` takes the same `excluded`.
  `SyncOptions` is no longer `Copy`; build it with
  `..SyncOptions::default()`.

## [0.45.0] - 2026-11-24

### Changed

- `hpm install` now installs the packages a project's packages require, not
  only the ones it lists. A package whose version requires another (a rig
  that needs a shared toolkit) used to load without it unless the project
  listed both. Install now chooses every required package at the newest
  version that fits all requirements and the project's `[compat].houdini`,
  writes its Houdini package file, and records it in `hpm.lock`. A path or
  URL dependency brings what its own `hpm.toml` requires. When the
  requirements cannot all be met, install stops before downloading anything
  from a registry and names the packages that disagree.
- A required package keeps the version `hpm.lock` recorded while it still
  fits. `hpm update` chooses them all again, the newest that fits, and does
  so even when every listed dependency is current. `--frozen-lockfile`
  requires every required package locked with a checksum, and fails rather
  than choose a version the lock does not record.
- A registry dependency written as a range is installed at the newest
  version in it that fits, instead of failing with "version not found".
- `hpm clean` also keeps every package a project's `hpm.lock` records, at
  the locked version. A required package the lock kept at an older version
  would otherwise be deleted whenever a newer version that also fits was
  installed for another project.

### Added

- `hpm_core::registry::closure`: the loop that finds a project's whole
  package set (`select_closed`, with a `VersionSource` for where versions
  come from, and `select_keeping` for keeping a lock's versions while they
  fit), shared by `hpm install` and applications that embed hpm.
- `ProjectManager::sync_dependencies_with(lock, SyncOptions)`, with
  `SyncOptions { frozen, refresh }`, and `ProjectError::Resolution`.
- `hpm_package::retry_transient`, the brief retry `atomic_write` already
  used for the Windows errors a scanner or indexer causes for a moment
  (access denied, sharing and lock violations), is now public.

### Fixed

- A dev copy a project still used could be deleted on Windows. A reclaim
  moves a copy it judges unused aside to a hidden tombstone, asks again, and
  moves it back if it has been claimed since. A scanner opening the tombstone
  could refuse that move back for a moment, and the next reclaim deleted
  every tombstone it found. The move back now retries, and a tombstone whose
  copy is in use again, with its place still free, is put back instead of
  deleted.
- The second check matched a project's `hpath` to the copy by resolving the
  copy's path, which fails while the copy is moved aside. So a claim spelled
  differently from the copy's own path (an 8.3 short name, `..`, a link along
  the way) did not count. The match now resolves the container, which stays
  where it is, and compares hashes. A container path that cannot be resolved
  for any reason other than not existing keeps the copy.
- On Windows, a git registry given the path `//` (or `//<name>`) was pinned
  to `C://...`, which git reads as a URL with the transport `C`. Such a
  path is now refused as naming no directory.

## [0.44.1] - 2026-11-23

### Fixed

- `hpm_core::registry::solve::solve` and `solve_with` no longer depend on
  the order a version lists its `deps` in. When a set had more than one
  answer, the search took the first one in that order, and the same release
  reaches callers in different orders: a registry serves the publisher's
  manifest order, a manifest read offline comes out sorted. So two
  applications solving the same project could select different versions.
  The requirements are now taken by name, then requirement; the
  `SolveError::Conflict` explanation follows the same order. The order of
  the packages passed in still decides which gets its newest version first.

## [0.44.0] - 2026-11-23

### Added

- Optional `app` and `icon` fields on table-form `[scripts]` entries.
  `app = true` marks a script that opens a program the user works in, so a
  frontend that presents scripts can offer it as a launch target of its own;
  `icon` names a package-relative PNG or SVG that represents it. Like `label`
  and `description`, they are metadata only: `hpm run` treats an app like any
  other script and HPM never reads the icon. `hpm check` lists the apps and
  warns about an `icon` that is not a file in the package. A manifest using
  either field cannot be read by an earlier HPM.

## [0.43.1] - 2026-11-22

### Fixed

- The Linux release binary runs on distributions older than the build
  machine. It was built on Ubuntu 24.04 and needed glibc 2.39, so it failed
  to start on Rocky or Alma Linux 8 and 9, Ubuntu 22.04 and Debian 12. It is
  now built on AlmaLinux 8 and needs at most glibc 2.28, as Houdini 22 does;
  the release refuses a binary that needs more.
- `url` updated to 2.5.9 for RUSTSEC-2026-0592 (stack overflow in
  `Url::origin()` on nested `blob:` URLs).

## [0.43.0] - 2026-11-20

### Changed

- `hpm_core::registry::solve::SolveError::Conflict` says in data, not only in
  its text, why each version of the package it could not place was ruled
  out. `Rejection::reason` (a string) is replaced by `Rejection::causes`, every
  requirement between that version and the selected versions that fails,
  each a `Cause`: `ExcludedBy` (a selected package requires this one, and
  this version does not meet it), `Requires` (this version requires a
  selected package, and its selected version does not meet it) or
  `Unavailable` (this version requires a package with no usable version,
  with that package's own `SolveError`). Each names the package and version
  it means as a `Selected`, whose `Origin` says whether the project lists it
  (and whether it is pinned) or which chain of requirements pulled it in,
  and `Conflict` gains the same `origin` for the unplaced package. An
  application that embeds hpm can now tell a user which of their own
  packages to update or pin, instead of naming a package they never listed.
  The error's text is unchanged.

### Fixed

- `solve_with` given raw build rows rather than the version view no longer
  treats each installable row of a version as a separate candidate. It
  searched such a version once per row and named it once per row in a
  conflict; it is now one candidate standing for the row install would pick
  (the host's build, else a universal one). A pinned version's `Selection`
  carries that row too, among the version's live rows, where it carried the
  version's first row even when that row was yanked. Solving raw rows and
  solving the version view now give the same result.

## [0.42.0] - 2026-11-19

### Fixed

- `hpm_core::registry::solve::solve` and `solve_with` no longer choose a
  version with no build for the host platform. Such a version still lists
  (a version picker shows it), so an unpinned or offered package could be
  given its newest version, which install then refused with
  `NoCompatibleBuild`, although an older version had a build for the host.
  The solver now applies install's rule: a version is a candidate only when
  it has a build for the host or a universal one. A pinned version is kept
  as before and install names it. A package with no such version is
  `SolveError::NoVersionForPlatform`, a new variant, so a caller matching
  `SolveError` exhaustively needs an arm for it.

### Added

- `hpm_core::registry::solve::solve_for_host` solves for a named platform
  rather than the one hpm runs on.
- `hpm_core::registry::has_build_for` says whether install could use a
  registry entry on a given platform, the rule the solver applies, so a
  caller that ranks versions itself does not need its own copy.

## [0.41.0] - 2026-11-18

### Added

- `hpm_core::registry::solve::solve_with` chooses versions for a set of
  packages together with the packages those versions require. The caller
  passes the packages it can offer; one is part of the answer only when a
  chosen version requires it, and it constrains nothing while it is not. A
  version whose requirements cannot be met, because the required package has
  no version that fits or rules the version out itself, is passed over for an
  older one. A caller that added required packages to the set and solved
  again could alternate between two answers without ever finishing. `solve`
  is unchanged.

### Documentation

- The documentation is restructured. The single user guide is split into
  getting-started pages (install, quickstart, concepts), eleven task guides,
  and reference pages for the CLI, `hpm.toml`, configuration, the lock file,
  on-disk files, environment variables and registry formats, with
  troubleshooting and upgrade notes on their own pages. Links to
  `user-guide.html` on hpm.readthedocs.io redirect to the quickstart.
- Corrected where the docs disagreed with hpm: the store layout
  (`~/.hpm/packages/<slug>@<version>/`), that `hpm install` installs exact
  versions and does not install a dependency's own dependencies, that
  `[python_dependencies]` take PEP 440 specifiers (no `^`, no bare version)
  and are not pinned by `hpm.lock`, the release file names, and the error
  messages quoted in troubleshooting.
- The `[stage]` examples in the manifest reference and the README excluded
  `build/**` while placing files from `build/`. An exclude wins over a
  place rule, so a package copied from them shipped without its plugin. The
  examples and the HDK guide now show a layout that works.
- The documentation names no registry or product. Examples use one invented
  studio registry throughout, the one "Run a studio registry" sets up, and
  the publishing guide no longer points at a specific registry. Earlier
  entries in this changelog were reworded to match.
- A test (`crates/hpm-cli/tests/docs.rs`) checks the docs against the code:
  both site indexes list every page, links and anchors resolve, `toml`
  examples load, and the flags in the CLI reference match the real ones.

## [0.40.2] - 2026-11-14

### Fixed

- `[stage]` place rules: `to = ""` and a `to` ending in `/.` now name a
  directory, so each file keeps its name under it. Before, `to = ""` put
  matched files at the image root itself (a nameless zip entry in
  `hpm pack`, a failed copy in `hpm build`) and `lib/.` became a file
  named `lib`.
- Two files placed at the same archive path now fail `hpm pack`,
  `hpm build` and dev installs with an error naming both files. `hpm pack`
  used to stop on a duplicate zip entry, and `hpm build` and dev copies
  silently kept whichever file came last.

## [0.40.1] - 2026-11-13

### Fixed

- Windows: installing an archive with files in subfolders failed with
  "Archive contains path traversal attempt" (for example `otls/a.hda`).
  The path check read zip entries as native Windows paths, whose `\`
  separators it refuses; it now reads each entry's own `/`-separated name.
  0.40.0 shipped no Windows binary because of this.

## [0.40.0] - 2026-11-13

### Security

- A git registry's url is checked before it reaches `git`, and git runs
  with only the https, ssh and file transports, no credential prompt and
  none of the inherited variables that redirect it to another repository.
  A registry declared in a project's `hpm.toml` could otherwise make
  `hpm install` run commands or clone into directories outside hpm's cache.
- Git registry indexes are cached by a digest of their remote URL instead of
  their display name, so a project registry that reuses the name of one of
  yours can no longer seed or replace its index; a clone whose origin no
  longer matches is cloned again.

- A project's `.hpm/config.toml` can no longer set `[storage]`, `[projects]`
  or `[signing]`. A cloned repository could use them to move hpm's home into
  its own tree, so that `hpm install` ran a tool the repository shipped, to
  redirect where packages are stored, or to choose the key `hpm pack` signs
  with.

- Archive extraction confines every entry to the install directory. A
  tar.gz package whose member named an absolute path (in the header, a GNU
  long-name record or a PAX `path`) was written to that path at install
  time. Entries with a root, drive or `..` component, or a backslash, colon
  or NUL in a name, are now refused on every platform.

- A `[stage]` place rule's `to` must stay inside the install image. A path
  dependency's `to` with `..` or an absolute path made `hpm install` write
  its file anywhere the user could write; `hpm build` and `hpm pack` had
  the same flaw.

- Package names and versions from manifests, lockfiles and registries can
  no longer name paths outside the store, archive cache or fetch staging:
  every such path is built from a checked name (letters, digits, `.`, `_`,
  `-`; at most `creator/slug`) and a semantic version. A registry entry that
  names a different package or version than was asked for, or carries a
  version that is not semver, is refused.

- A downloaded package must declare, in its own `hpm.toml`, the package and
  version it was requested as. An archive claiming another package's
  identity was stored in that package's slot and served to every project on
  the machine that later asked for it.

- `hpm install` reproduces `hpm.lock`: every package the lock pins at the
  manifest's version must match its locked checksum, whether freshly
  downloaded (checked before it reaches the store) or reused from the store.
  A registry or mirror that served different bytes for a locked version was
  installed, and the lock rewritten to match. `ProjectManager::sync_dependencies`
  applies the same check for embedders.
- A project with a committed `hpm.lock` now installs on a machine whose store
  has never held its packages; it used to fail with "recorded in the lock
  file but is not installed".

- Saves of lockfiles, config, Houdini package files and records stage to a
  temporary file created exclusively under a fresh name, so a link planted
  at `<file>.tmp` in a cloned project no longer makes a save overwrite the
  link's target.
- A project whose `.hpm` or `.hpm/packages` is a link is refused before hpm
  writes or deletes package files there; the stale-manifest sweep removes
  only regular files.

- An embedder's bearer token is sent only to
  https API registries, and for a project's registries only to the https
  origins of the registries configured for the user. A project that declared
  its own registry, or any plain-http registry, received the token.

- hpm fetches registry answers and package archives only over https, or
  plain http to this machine (`localhost`, `127.0.0.0/8`, `::1`); redirects
  follow the same rule and never step down from https to http. Plain http
  to another host let anyone on the path replace what was installed.

- A package's `[python_dependencies]` entry is one plain requirement: names
  and extras must be PEP 508 names and versions only version-specifier
  characters. A version holding a line break could add pip options such as
  `--index-url` to the requirements file shared by every installed package,
  or a direct URL to build from. A `-` that does not follow a letter or
  digit is refused too, since `>=1 --config-settings=...` would pass a
  per-requirement option.

- The bundled uv moves from 0.5.9 to 0.13.6, past the advisories against
  0.5.9 (wheel entry points and RECORD files writing or deleting outside the
  venv, archive-parsing differentials, a distrusted CA in uv's bundled
  roots). The download is checked against a SHA-256 pinned in hpm for each
  platform before it is extracted, only a regular file is accepted as the
  binary, and it is installed under `tools/uv-<version>/`, so a version bump
  replaces it; the unversioned `tools/uv` of older hpm is removed.

- Bounds on what a registry or package can make hpm consume: an archive
  may expand to at most 1,000,000 entries and 256 GiB, a registry answer may
  be at most 64 MiB, and connections must open within 30 s. Downloads no
  longer have a 5-minute cap on the whole transfer (large packages on slow
  links were cut off); a download that sends nothing for 2 minutes fails.

- Extracted package files no longer take setuid, setgid or sticky bits, or
  group or world write permission, from the archive.

- `hpm pack` and `hpm build` refuse to package a PEM private key (however it
  got into the tree) and a link that points outside the package; such a link
  used to be packed as the file it pointed at.

- On Windows, `hpm run -- <args>` refuses a forwarded argument holding a
  double quote or a line break: cmd.exe ends its quoting at either, so the
  rest of the argument could run as a second command.

- Text from registries and package manifests (search results, package
  descriptions, warnings and errors carrying them) is printed without
  control characters or Unicode bidirectional controls, so it cannot inject
  terminal escape sequences (hidden or recoloured output, hyperlinks, a
  changed window title).

- Release binaries are published with a `.sha256` file, and a binary already
  on a release is never replaced (a rerun with identical bytes is a no-op;
  different bytes need a new version tag). A tag that does not match the
  workspace version fails CI.

- Package archives are decoded only as Stored or Deflated zip entries (and
  tar.gz); the bzip2, deflate64, LZMA, PPMd, XZ, zstd and AES decoders are no
  longer built into hpm, removing their code (zstd's in C) from what an
  untrusted archive can reach. Archives `hpm pack` writes are unchanged.

### Changed

- Upgrade note: a zip package archive whose entries use a compression method
  other than Stored or Deflated now fails to extract; repack it with
  `hpm pack` or a standard zip tool.
- Upgrade note: on Windows, `hpm run` arguments may not contain `"`, line
  breaks, or a `%NAME%` variable reference (cmd.exe would expand it before
  quoting); `%04d`-style frame patterns, a lone `%`, `&`, `|`, `<`, `>` and
  `^` still pass through inside quotes.
- Upgrade note: a package containing a symlink to a file outside the package
  directory no longer packs or dev-installs; replace the link with the file.
- Upgrade note: the first Python install after upgrading downloads uv
  0.13.6 into `~/.hpm/tools/uv-0.13.6/`.
- Upgrade note: `[python_dependencies]` entries with direct URLs (`name @
  url`), environment markers, or characters outside version specifiers now
  fail the manifest load.
- Upgrade note: API registries, registry download URLs and URL
  dependencies on plain http to another host are refused; serve them over
  https.
- `ApiRegistry::with_auth_token` refuses a token for a registry that is not
  https.
- Upgrade note: a project whose `.hpm` or `.hpm/packages` directory is a
  symlink or junction no longer syncs; make it a real directory.
- Upgrade note: `hpm install` stops when `hpm.lock` exists but cannot be
  read, instead of warning and regenerating it; delete the file to resolve
  and lock again.
- Upgrade note: `--frozen-lockfile` fails when a registry or URL dependency
  has no lock entry with a checksum at the manifest's version.
- `ProjectManager::sync_dependencies` reads the project's `hpm.lock` and fails
  when it exists but cannot be read; `sync_dependencies_with_lock` takes the
  lock explicitly.
- Upgrade note: a URL dependency whose key or `version` differs from the
  package path and version in the archive's `hpm.toml` now fails to install
  (a bare-slug key still matches the slug).
- API: `StorageManager::install_into_cas` takes the requested name and
  version and refuses a package that declares a different identity.
- Upgrade note: a URL dependency's `version` must be a semantic version.
- API: `StorageManager::get_package_path`, `storage::layout::cas_dir`,
  `download_key`, and `StoreLayout::{cas_dir, dev_container, staging_dir}`
  now return a `Result`; embedders add `?`.
- Upgrade note: a `[stage]` place rule whose `to` has a `..` component, a
  leading `/`, a drive, a backslash or a colon now fails the manifest load.
- Upgrade note: `hpm pack`, `hpm build` and dev copies of path dependencies
  refuse a staged file whose name contains a colon or a backslash (such a
  name means a drive, a stream or a separator on Windows, so the same
  package would install differently there); rename the file.
- Upgrade note: `[storage]`, `[projects]`, `[signing]` and `[[registries]]`
  in a project's `.hpm/config.toml` are now ignored with a warning; set them
  in `~/.hpm/config.toml` instead, or declare a project's registries in its
  `hpm.toml`. `[install]` still applies from a project config.
- Upgrade note: git registry urls starting with `-` or naming a host that
  starts with `-`, using the
  `<transport>::` helper syntax, or the `git://` or `http://` schemes are now
  rejected when `config.toml` or `hpm.toml` is loaded, naming the registry.
  Use `https://`, `ssh://`, `file://`, `git@host:path` or a local path.
- Git registry indexes are now cloned under `~/.hpm/registry/<digest>/`; each
  is cloned once more after upgrading, and the old `~/.hpm/registry/<name>/`
  directories can be deleted.
- `hpm_config::Config::registry_cache_path` is removed: the cache directory
  is derived from the remote URL, not the registry name.
- API: `GitRegistry::new(name, remote_url: &str, registry_cache_root: &Path)`
  returns a `Result` (the URL is validated) and takes the root holding every
  git registry's clone, appending a digest of the remote itself, instead of
  the registry's own cache directory.

## [0.39.1] - 2026-11-13

### Fixed

- On Windows, a dev copy could be removed while a project still pointed at
  it, so Houdini lost the package until the next sync. The likeliest cause:
  another process (an antivirus scanner, a search indexer) briefly holding
  a just-written file made the write of the project's claim on the copy
  fail, the sync only logged it, and the next cleanup saw a copy nobody
  claimed. Writes hpm stages and renames (lockfiles, config, Houdini
  package files, claims) now retry briefly when Windows refuses them that
  way; a claim that still cannot be written fails the sync instead of being
  logged; and a claim in the middle of being written always keeps its copy.
- 0.39.0 shipped no Windows binary: its Windows test run failed with this
  symptom (a project's dev copy gone while the project used it).
  0.39.1 is the first Windows build of 0.39; see 0.39.0 for what changed.

## [0.39.0] - 2026-11-13

### Fixed

- Project discovery no longer skips a project whose folder name merely
  starts with an ignore pattern. `[projects] ignore_patterns` matched
  prefixes, so the default `temp` skipped `temporal-fx/` and `template/`,
  `archive` skipped `archive-tools/`, and so on; `hpm clean` then saw that
  project's packages as unused and removed them. A pattern now matches a
  whole folder name. **Upgrade note:** a pattern written to skip a family
  of folders by prefix (`backup` for `backup-2025/`) now skips only the
  folder with exactly that name; list the others too.
- The checksum `hpm.lock` records for a package now frames each file's path
  and contents with their lengths. The old digest concatenated them, so two
  different package trees could hash the same (file `a` holding `bc` and
  file `ab` holding `c`). New entries are written as `v2:<hex>`; an entry
  without the prefix, as every existing lockfile holds, is still verified
  the old way, so no lockfile breaks. **Breaking (hpm-core API):**
  `tree_hash::hash_tree` returns the `v2:` digest; `tree_hash::hash_tree_as`
  recomputes a tree in the format a lock recorded.
- Installing a package whose slug and version match another creator's
  package already in the store (`acme/tools@1.0.0` and `studio/tools@1.0.0`)
  failed silently: the store keys packages by slug, and the install handed
  back the other creator's copy. It now stops with an error naming both.
  Keeping both at once needs a store layout change, which is not part of
  this release.

### Changed

- `hpm pack` names the archive after the package slug instead of its
  display name: `{slug}-{version}[-{platform}].zip` (`studio-tools-1.0.0.zip`
  rather than `Studio Tools-1.0.0.zip`). A display name could hold
  characters Windows refuses in file names (`:`, `?`, `*`, ...), and two
  packages sharing one could overwrite each other's archive. Read the path
  from `hpm pack --json`'s `archive` field rather than guessing it.

## [0.38.2] - 2026-11-13

### Fixed

- A sync could fail with "create dev copy target ... Invalid argument"
  (seen on macOS) when it installed a new version of a path dependency
  while an earlier sync's background cleanup was removing that version's
  then-empty folder. The install now recreates the folder and carries on.
- 0.38.1 shipped no Windows binary: a test of this cleanup failed once on
  the Windows build (an older version's copy was gone while a project
  still used it). It has not recurred and its cause is not yet known; the
  test now reports what it found. 0.38.2 is the first Windows build of
  0.38; see 0.38.0 for everything that changed.

## [0.38.1] - 2026-11-12

### Fixed

- hpm builds on Windows again. 0.38.0's Windows build failed (a logging
  import was compiled only on Unix), so 0.38.0 shipped no Windows binary;
  0.38.1 is the same release with that fixed. See 0.38.0 below for what
  changed.

## [0.38.0] - 2026-11-12

### Fixed

- `hpm add creator/slug@1.0.0` writes the dependency as `creator/slug`.
  It wrote the key `"creator/slug@1.0.0"`, which nothing could install.

- `hpm clean` no longer removes a version of a package that another kept
  package depends on when the project itself pins a different version of
  it; whether it was kept used to depend on the order of the project's
  dependencies. A package depending on another version of a package
  already in its chain is also kept now.
- `hpm add` resolves against the project's `[[registries]]` when it
  declares any, as `hpm install` does, instead of always the configured
  registries.

- A `[compat].houdini` range semver cannot read (`==21`, or an operand with
  a leading zero such as `22.00`) no longer counts as matching every
  Houdini. `hpm global add` and dependency solving now judge a range the way
  Houdini evaluates the package's `enable` (checked against Houdini 22.0's
  own evaluation: a version is compared over the operand's components, so
  `21.0.445` equals `21` and is below `21.1`). The emitted `enable` strings
  are unchanged.
- A range written with a single `=` (`=21`) has a lower bound again, so the
  project's Python version is chosen from it instead of skipped.

- Installing one version from two places at once (hpm and an embedding
  application, or two syncs) no longer corrupts the store copy. Each fetch now
  extracts into a directory of its own, and a store copy is copied into a
  private staging directory and renamed into place, so the store never
  shows a half-copied tree.
- A download whose extraction failed (a crash, or an entry refused as a
  path traversal) is no longer installed on the next attempt as it stood,
  unverified. Nothing in fetch staging is reused.
- An archive with a root-level file whose name begins like a directory
  beside it (`a` next to `ab/`) no longer loses that file on extraction.

- `fetch_manifest` (used by embedders) finds a package already in
  the store when asked by its scoped `creator/slug` name. It looked in the
  wrong directory, missed, and downloaded and re-copied the package over a
  live store copy. It also stages downloads under `home_dir` like every
  other install, instead of beside `packages_dir`.
- `fetch_manifest` with `"latest"` picks the highest non-yanked release
  instead of the highest version outright.

- `hpm init` writes a valid `python/__init__.py`. It used to begin with an
  empty string literal followed by bare text, which Python rejects.

### Changed

- Python venvs, the bundled uv, uv's cache and config, and the managed
  CPython it downloads now live under the configured `[storage] home_dir`
  (`venvs/`, `tools/`, `uv-cache/`, `uv-config/`, `uv-python/`). They
  always went to `~/.hpm` whatever it said. **Upgrade note:** with a
  custom `home_dir`, the copies an older hpm left in `~/.hpm` are not
  moved or cleaned up; the first sync rebuilds venvs under the new home,
  and the old directories can be deleted by hand. With the default home
  nothing moves. `prepare_script_env` reads the
  user's configuration for the same home.

- `[install] parallel_downloads` now bounds how many packages a sync
  installs at once (it was read but never used), and must be at least 1:
  a config file with `parallel_downloads = 0` (which meant nothing before)
  now fails to load until the line is removed or raised. `[install] path`, which
  was never used, is gone from the config; an existing file holding it
  still loads, with a warning. Any other unknown key in a config file is
  now an error that names it (a misspelt `[registry]` or
  `paralel_downloads` used to be ignored). Config files written by
  `Config::save` (as embedders do) still load.

- More of `hpm.toml` is checked when it is read rather than by
  `validate()` later: the package version must be semver, a `python`
  selector must be a Python version (a script's `python` pin was never
  checked), platform keys in `[stage.platform]`, profile platforms and
  per-platform operator sources must be known platforms, and a script's
  `when` may only use `os` (and a conditional `cmd` must not be empty).
  Errors name the bad key or value instead of "did not match any
  variant".

- **Stricter `hpm.toml`:** a dependency table with an unknown or misplaced
  key is now an error that names it, instead of the key being dropped
  (`registy = ...` and `optinal = true` used to give an unpinned, required
  dependency; a path dependency's `version` vanished; `{}` parsed). The same
  holds for `[python_dependencies]` tables, which must give `version` and/or
  `extras`. Every installable package published on the registry this was checked
  against still parses.
  **Upgrade note:** the rule applies to every `hpm.toml` hpm reads, including
  packages from `url = ...` dependencies and copies already in the store. A
  store copy whose manifest is now refused is skipped (with a warning) when
  listing installed packages, and reinstalling it names the manifest error;
  move the copy and its `.files.json` aside (as for a repair) once a fixed
  version is available.
- `hpm list --output json`: a path or URL dependency's `spec` no longer
  carries `"optional": false`.

- `hpm.lock` no longer records `url = "unresolved"` for a registry
  dependency that was already installed when no previous lock entry knew
  its source. hpm now looks the download URL up in the project's registries
  (only in that case), and stops with an error when it cannot. Existing
  lockfiles holding `"unresolved"` still pass `--frozen-lockfile`, which
  compares versions only and never contacts a registry, and the next lock
  rewrite replaces the placeholder.

- `hpm clean` stops with an error, instead of deleting more, when it cannot
  read something that decides what is in use: the global-install directory
  or an entry in it, a dev copy's user records, or an entry in a project
  search root. A dev copy whose records cannot be read is kept.

- An install never replaces a store copy that is already there (a running
  Houdini may have it loaded); `hpm global add` used to. To repair a damaged
  copy, move it and its `.files.json` aside first. A tree without `hpm.toml` or a stale link is still replaced.

- `[storage] cache_dir` is honoured: downloaded archives are cached there.
  They used to go to `<home_dir>/cache` whatever it said. Archives an older
  hpm left in `<home_dir>/cache`, and extracted downloads left in
  `<packages_dir>/../fetch` when `packages_dir` is outside `home_dir`, are
  still reclaimed by the fetch-staging sweep and by `evict_download`.

- `hpm check` (and the check `hpm pack` runs first) measures package size
  over what pack would ship, so a gitignored `build/` or `target/` tree no
  longer triggers "Package size is large" or "Large file detected". A
  file in the package that cannot be read is now an error instead of
  silently skipping the size check.
- `hpm init` prints its package tree sorted, with correct `└──` /
  `│` connectors.
- `hpm install` no longer draws a spinner (which ignored `--quiet`).
- `-v`, `-q`, `--color` and `-C` work after the subcommand too
  (`hpm update -v`). `--output <format>` still goes before it.
- `-C <dir>` now means "run in `<dir>`" for every command: `add`,
  `remove`, `update`, `list`, `install` and `audit` used to ignore it.
  Relative paths in other arguments resolve against it, as with
  `git -C`. `check`, `pack` and `run` take `-m/--manifest` like the
  other project commands.
- Without `-v`, stderr carries only warnings and errors: the timestamped
  INFO lines that preceded every result (and the JSON error document) are
  gone. Warnings the user should act on (an old or unreadable lockfile,
  an existing dependency being replaced, a skipped update requirement)
  go through the normal warning output.
- Invalid values are refused with a usage error (exit 2) instead of
  being accepted: `init --vcs` takes `git` or `none` (`--vcs gti` used
  to skip git silently), `registry add --type` takes `api` or `git`,
  `build`/`pack --platform` a known platform, `global --houdini` a
  Houdini version, and `clean --python-only` conflicts with
  `--comprehensive`.
- **Exit codes:** `hpm audit` exits 1 when a checksum or installed-file
  check fails, or `hpm.lock` cannot be read (printed as `FAIL`; the
  advisories still only warn). `hpm registry update` exits 1 when a
  registry could not be refreshed, after reporting each one; it used to
  print "complete" and exit 0. `hpm --output json update` needs
  `--dry-run` or `--yes`; it used to apply the updates without asking.
  Scripts that relied on exit 0 from these now see the failure.
- `hpm update` stops on an `hpm.lock` it cannot read instead of treating
  the project as unlocked, and on a package name that is not a
  dependency instead of ignoring it.
- The JSON error document honours `--output json-compact` and
  `json-lines` (one line) instead of always being pretty-printed.
- `hpm pack` refuses a host platform missing from `[compat].platforms`
  with the message `hpm build` gives, and both list the declared
  platforms by name (`linux-x86_64, macos-aarch64`). A package directory
  that cannot be listed while looking for `{slug}.json` or `README.md` is
  now an error instead of counting as "not there".

- `hpm init` no longer writes a root `package.json`. Nothing read it: hpm
  writes each dependency's Houdini package file at install time, and
  `hpm pack` generates the shipped `{slug}.json`. Existing files are left
  alone, and `hpm init` in a directory that has one still works.
- `hpm check` no longer reports the two "[OK] Generated ... package.json"
  lines in `info`; they checked output from an emitter nothing else used.

### Removed

- **Breaking (hpm-core API):** `ProjectManager::add_dependency` and
  `ProjectManager::remove_dependency`, `storage::PackageSpec`,
  `storage::VersionReq`, `InstalledPackage::is_compatible_with` and
  `ProjectError::NoMatchingVersion`. Nothing called them; they also
  wrote ranges into `hpm.toml` that install then looked up as exact
  versions, and read a bare version as `^x.y.z`. Edit dependencies with
  `project::manifest_edit` (what `hpm add` / `hpm remove` use) and run
  `sync_dependencies`.
- **Breaking (hpm-package API):** `PackageManifest::generate_houdini_package`,
  `ManifestEnvEntry::to_houdini_env_value`, `HoudiniEnvValue::replace` and
  `DependencySpec::validate`. `generate_houdini_package` emitted a
  different file from the one hpm installs; use
  `generate_houdini_native_package(_for)` for the shipped `{slug}.json`.
- **Breaking (hpm-core API):** `ProjectManager::generate_houdini_manifests`.
  It emitted without the package's venv; `sync_dependencies` writes the
  manifests.
- `ProjectManager::lock_file` builds `hpm.lock` from a sync (the CLI's
  lock building moved into hpm-core), and `PythonDependencySpec::version_req`
  and `Platform::host_id` replace copies of the same logic.
- **Breaking (hpm-config API):** `InstallConfig::path` is removed and
  `parallel_downloads` is a `NonZeroUsize`.
- **Breaking (hpm-package API):** `Condition::python` and
  `ScriptEnv::python` are `PythonTag`s; `PlatformStaging::entries` and
  `OperatorSource::PerPlatform` are keyed by `Platform`; `ScriptEnv::cmd`
  is a `ScriptCommand` (`ScriptVariant`/`ScriptCondition`, `os` only);
  `Platform::os_key` returns `OsKey`; `ManifestEnvEntry::lower` and
  `lower_conditional` take an `InstallSource` instead of `is_dev`.
- **Breaking (hpm-package API):** `PythonDependencySpec::Detailed`'s
  `optional` is a `bool` and `extras` a `Vec<String>` (they were `Option`s),
  and `PythonDependencySpec::extras()` returns a slice.
- **Breaking (hpm-package API):** the free functions in `env_value`
  (`compile_houdini_req`, `houdini_req_lower_bound`,
  `houdini_req_has_upper_bound`, `normalize_hpackage_houdini_req`). Use the
  methods of `HoudiniRange`. **Breaking (hpm-core API):**
  `python::collect_python_dependencies` is no longer `async`; a Houdini
  version with a non-numeric minor (`21.x`) is now an error.
- `hpm_core::packer::pack_package` does everything `hpm pack` does except
  signing-key resolution and rendering, so embedders get the same
  archive, gates and warnings; `CompatConfig::resolve_target_platform`
  (hpm-package) picks the target platform for pack and build.
  **Breaking (hpm-core API):** `PackResult::platform` is an
  `Option<Platform>` (it was a string; it serializes the same).
- Package validation moved into `hpm_core::check` (`check_package` returns
  a `Report` of typed findings), for pack and embedders to share.
- **Breaking (hpm-core API):** `LockFile::has_changes`. What it checked
  (`--frozen-lockfile`) is `ProjectManager::lock_is_current`, which compares
  a sync's outcomes with the lock without building a new one.
- **Breaking (hpm-core API):** `python::get_venvs_dir`. The Python
  subsystem takes a `python::PythonHome` (`PythonHome::for_storage(&config.storage)`,
  or `PythonHome::of_user()` for `~/.hpm`): `initialize`,
  `resolve_dependencies`, `resolve_combined`, `ensure_script_venv`,
  `bundled::ensure_uv_binary` / `ensure_managed_python` / `run_uv_command`,
  `VenvManager::new` (now infallible) and `VenvManager::with_venvs_dir`,
  and `PythonCleanupAnalyzer::new` (now infallible) take one.
  `prepare_script_env(entry)` keeps its signature and resolves the home
  from the user's configuration; `prepare_script_env_in(home, entry)` takes
  it explicitly.
- **Breaking (hpm-core / hpm-config API):** `archive_fetcher::cas_install_dir`,
  `archive_fetcher::fetcher_install_dir`, `StorageConfig::package_dir` and
  `FetchManifestError::NoVersionsAvailable`. Use `storage::StoreLayout`
  (`StorageManager::layout()`) or `storage::layout::cas_dir` /
  `download_key`; `StorageManager::get_package_path` and `package_exists`
  are unchanged and now accept a scoped name too.

## [0.37.0] - 2026-11-11

### Fixed

- **Dev copies no longer pile up.** A path dependency that is installed as a
  copy (any package with `[compat].platforms`, or `link = false`) gets a new
  copy under `~/.hpm/packages/_dev/` each time one of its shipped files
  changes, and only `hpm clean` ever removed the old ones. One machine
  collected about 490 copies and 500 GB. Every `hpm install` / sync now
  removes the copies it supersedes, once no project's packages point at them
  and no process recorded as using them is still running. Copies made by an
  earlier hpm are removed by `hpm clean`, which now checks what every project
  points at first. When a project moves to a new version of a dev package, the
  old version's copies go too, once no other project still uses that version.
- A dev copy cut short (hpm crashed or was killed mid-copy) no longer leaves
  its unfinished staging directory behind for good: it is removed once the
  process that was copying is gone.
- On Windows, a dev install no longer fails with "The process cannot access
  the file because it is being used by another process" (os error 32) while
  something else has the package's `_dev` folder open: another install, a
  clean-up pass, or Explorer showing the folder.
- `hpm clean` no longer leaves a half-deleted dev copy behind when a running
  Houdini has files open in it on Windows, and can delete read-only files
  (older dev copies carried a `.git` directory).

### Added

- For embedders: `hpm_core::process_users` (a process record and the rule for
  whether it still runs), and `hold_project_dev_copies`,
  `record_project_process`, `record_process_user` / `release_process_user` to
  name a process as a user of the dev copies it reads.

## [0.36.1] - 2026-11-08

### Added

- **Installs record their files, and `hpm audit` checks them.** A package
  installed from a registry or URL now gets `<slug>@<version>.files.json`
  beside its directory, listing the path, size and SHA-256 of every file the
  archive installed. `hpm audit` compares each locked package with that record
  and warns about every file that is missing, cut short or changed. Files
  Houdini and Python add to a package while it is used (`__pycache__`, HDA
  backups) are not in the record and are never reported. Packages installed
  by an earlier hpm have no record until they are next installed. For
  embedders: `hpm_core::install_manifest::verify` and
  `StorageManager::verify_installed`.

## [0.35.2] - 2026-11-06

### Fixed

- **The user guide no longer points dev installs at the build tree.** Its HDK
  plugin pattern gated `HOUDINI_DSO_PATH` on `install_source = "dev"` with a
  path into `build/Release`. Since 0.35.0 a dev install is a copy of the staged
  image, which has no build tree, so that setting left a dev launch with no
  operators. The guide now points both kinds of install at the directory
  `[stage]` places the binaries into, and keeps `install_source` for values
  that really differ between them.

## [0.35.1] - 2026-11-02

### Added

- **`StorageManager::installed_at(dir)`** returns the installed package
  rooted at a directory inside the store, dev installs under `_dev/`
  included (which `list_installed` hides). It never chooses between
  versions; it is for callers that already know which install they want.

### Fixed

- **`ProjectManager::list_dependencies` reports a path dependency's dev
  install.** It chose each dependency's copy by version from the store
  listing, which hides `_dev/`, so a path dependency (a dev override)
  was handed the newest *registry* copy of the package. An embedder that
  runs hooks from that copy ran the
  released build's hook instead of the dev build's. The copy is now the
  install the package's emitted Houdini manifest points `hpath` at, which
  is what Houdini loads. Without a readable `hpath`, a registry
  dependency still falls back to its pinned version, and a path
  dependency reports no copy rather than a different build.

## [0.35.0] - 2026-11-02

### Added

- **`StorageManager::evict_download(name, version)`** forgets a version's
  cached archive and any extracted copy left in fetch staging, so an embedder
  that found an installed copy damaged can reinstall it from a fresh, verified
  download. A reinstall otherwise reuses a leftover staging copy as it stands,
  which would reproduce the damage. An embedder can use it to repair a
  package whose program the OS refuses to start.
- **`StorageManager::sweep_fetch_staging`** removes what earlier installs
  left in fetch staging, skipping entries younger than a given age so it
  never races an extraction in flight.
- **`hpm_core::disk_full`** recognises a full disk from an `io::Error`, an
  error's source chain, or a child process's message, with the per-platform
  codes that collide across platforms kept apart.

### Changed

- **`StorageError` has a new `Stage` variant**, returned when a dev copy's
  file set cannot be built from the workspace's ignore files and `[stage]`
  rules (a bad glob, an unreadable `.hpmignore`). Code that matches
  `StorageError` exhaustively needs an arm for it.

### Fixed

- **A dev copy installs the package's image, not its whole workspace.** A
  path dependency installed as a copy (including a `link = true` one that
  declares native platforms) cloned the entire workspace: `.git/`, cargo
  `target/` dirs, CMake build trees and virtualenvs. On a native package
  that came to 19 GB and 62,000 files, so an embedder's dev launch
  took longer than the request that asked for it. The copy now
  stages the same files `hpm pack` / `hpm build` would: `.gitignore` and
  `.hpmignore` (with `!` re-includes), `[stage]` include/exclude and the
  host's place rules, plus `hpm.toml`. The content hash covers only those
  files, so a rebuild in an ignored tree no longer forces a recopy. When the
  ignore files have no `!` rules, pack, build and dev copies also skip
  ignored directories instead of walking every file inside them. The dev
  copy's hashing and copying no longer block an async worker thread.

- **A managed Python damaged by a full disk repairs itself.** When the disk
  filled while uv was rewriting a fresh CPython's `_sysconfigdata`, the
  truncated file stayed behind, and every later `uv python install` stopped on
  it with `Unexpected end of file`, so no project with Python dependencies
  could resolve until someone deleted the copy by hand. A failed install check
  now reinstalls the managed interpreter once (it lives in HPM's own tree and
  is re-downloadable), unless the failure is the disk being full, which a
  reinstall cannot fix.
- **`hpm clean` keeps the version a project uses.** The collector looked an
  installed package up by bare slug in a map that kept one arbitrary version
  per slug, so with several versions in the store it protected whichever
  the scan met last and removed the one the project depended on, and a
  scoped `creator/slug` key matched nothing, so every package of a project
  written with scoped keys was classified orphaned. A dependency now resolves
  to the installed copy at the version it names (read as the solver reads
  it: a bare `1.2.3` is exactly that version), else the highest one its
  range admits; a path dependency protects only its `_dev/` install.

- **A download is no longer kept twice.** Every install extracted its
  archive into `~/.hpm/fetch/`, copied that into the store, and left the
  extracted copy behind, so each installed version took twice its size and
  the staging copy outlived the store's when the version was removed. Both
  fetch-and-install paths now go through one sequence that removes the
  staging copy once the store holds the package.

## [0.34.1] - 2026-10-19

### Fixed

- **A project's dependency reports the installed copy the project uses.**
  `ProjectManager::list_dependencies` matched an installed package by path
  alone, so with several versions in the store it returned whichever the
  scan met first. A project on a package's 1.76.0 with 1.40.1 also installed
  was handed 1.40.1: an embedder then ran that release's hooks, which it
  did not declare, and
  `generate_houdini_manifests` could point Houdini at the old copy. The copy
  is now the version the project manifest names, else the highest installed.

## [0.34.0] - 2026-10-19

### Added

- **Registry entries carry `deps`, and `registry::solve` chooses a set of
  versions that works together.** The registry index has always had Cargo's
  `deps` field, but `RegistryEntry` dropped it, so nothing could see that
  a package's 1.74 declares `acme/core = ">=0.47, <0.48"`, and a
  client taking each package's newest version paired it with `acme/core`
  0.48, which removed an API 1.74 calls. `RegistryEntry::deps` reads the
  field, and `registry::solve::solve` picks one version per package given
  the target Houdini and any pins: a pin stands, an unpinned package takes
  its newest non-yanked version whose `houdini_compat` admits the target and
  whose requirements agree with the rest of the set, backtracking until they
  do. A conflict names the package and the requirement that could not be
  met. It is pure over version lists the caller fetched, and is checked
  against a brute-force search by property.

### Changed

- Dependencies refreshed. `zip` 8 → 9 is the only semver-major move; the rest
  is a lockfile refresh within existing ranges. The tree went from 308 to 301
  crates.
- **An archive entry whose name is flagged UTF-8 but is not valid UTF-8 now
  fails the install** instead of extracting. `zip` 8 decoded such a name
  lossily, so the entry landed under a filename with U+FFFD in place of the
  bad bytes — a file that existed on disk under a name nothing in the package
  referred to. `zip` 9 reports the name as undecodable, and hpm surfaces that
  as an extraction error. Archives from ordinary tools are
  unaffected: names that are not UTF-8 are written without the flag and
  decode as CP437, as before.
- **Minimum supported Rust version raised from 1.85 to 1.89.** The declared
  1.85 had already stopped being true — `time` and `zip` 8.6 required 1.88 —
  and `aes` 0.9.3 now requires 1.89. Builds from the pinned `stable`
  toolchain are unaffected.

## [0.33.1] - 2026-09-22

### Fixed

- **`hpm pack --sidefx` now checks the descriptor it ships, not just the one
  it generates.** A package directory holding a hand-written `{slug}.json`
  has that file shipped verbatim, and it never passed through the generator
  — so the stricter path was the one hpm controls and the looser one was the
  one an author writes by hand, and `--sidefx` silently did nothing on
  exactly those packages. The descriptor that reaches the archive is now
  checked whichever way it got there: a bounded or object `enable`, an
  operand hpackage cannot read as `major.minor`, a clause it does not match
  (`>`, `==`), and a version it cannot store each fail the pack with the
  constraint named, instead of being refused at upload time by whatever tool
  publishes, in a message that does not say why. A hand-written file is still
  shipped byte for byte — the check only reads it, and never rewrites what an
  author wrote — and it reads only the fields it constrains, so a descriptor
  may carry Houdini keys hpm does not model. Generated descriptors go through
  the same check, which is what keeps the generator and the check from
  drifting apart unnoticed. A `hpackage.version` SideFX will store
  differently is reported rather than refused: `0.1.0` uploads as `0.1`, and
  the served archive's URL uses the trimmed form.
- **Forwarded `hpm run` arguments are quoted correctly on Windows.**
  Per-argument quoting escaped embedded quotes but ignored the backslash rule
  `CommandLineToArgvW` and the MSVC CRT parse `argv` with, where a run of
  backslashes before a `"` is halved. A trailing separator — `hpm run x --
  C:\out\` — came out as `"C:\out\"`, whose closing quote the child reads
  as literal data, so the argument never terminated and swallowed the rest of
  the command line; an argument already containing `\"` was escaped into a
  sequence that ended the argument early instead. Arguments that worked
  before are quoted byte-identically. One case has no fix at this layer and
  is now documented rather than attempted: `cmd.exe` expands `%NAME%` inside
  double quotes and its command-line parser, unlike a batch file's, offers no
  way to suppress it. The Windows and POSIX quoting are also no longer behind
  `#[cfg]` at their definition, so both are compiled and tested on every
  host — the Windows path had not been built by CI on Linux or macOS at all.

## [0.33.0] - 2026-09-10

### Added

- **`hpm pack --sidefx` emits the bundled `{slug}.json` in the form SideFX's
  hpackage repository accepts**, so an archive can be uploaded exactly as
  packed. Publishing there previously meant rewriting that json and
  re-zipping, which invalidated the SHA-256 and the Ed25519 signature `hpm
  pack` had just reported. The flag trims `hpackage.version` the way SideFX's
  `Version` does (`0.1.0` becomes `0.1`, which is also the version in the
  served archive's URL) and rewrites the `enable` expression's version
  operands to `major.minor`, padding a one-segment bound and keeping a
  three-segment one only when its build is zero. It changes nothing about an
  `hpm install`: the extractor skips this file and generates its own.
- **`--sidefx` refuses rather than emit a descriptor whose meaning changed.**
  A build-level bound such as `>=20.5.445` has no two-segment form, and
  truncating it to `>=20.5` would enable the package on builds
  `[compat].houdini` excludes — on hpm-managed installs too, since the same
  expression ships to both. A *bounded* range is refused outright, `^21`
  included: hpackage matches the whole `enable` value against one clause, and
  the per-clause object form its own docstring suggests is not a narrower gate
  but no gate at all. Houdini reads an object `enable` as a conditional map,
  loading the package when any key matches and warning `Unsupported value for
  enable` when none does, single-key objects included — measured with
  `hconfig` on 21.0.729 and 22.0.368. A missing `[compat].houdini`, a range
  compiling only to `<`, `>`, `==` or `!=`, and a missing or placeholder-only
  `README.md` are refused for the same reason: hpackage rejects each on
  upload with a message that does not name the cause.

### Fixed

- **The bundled Houdini descriptor is matched by exact filename.** `hpm pack`
  ships a hand-written `{slug}.json` verbatim instead of generating one, and
  chose between them with `Path::exists` — which APFS and NTFS answer
  case-insensitively. A package holding `FLOPs.json` for slug `flops`
  therefore shipped the author's file as the root descriptor when packed on
  macOS or Windows (in one real case carrying a hardcoded `G:/` drive letter)
  and shipped the generated descriptor when packed on Linux, so the same
  source tree produced a different archive depending on who built it. It also
  shipped that file twice, since the staging skip compares against the
  injected name byte-for-byte, and it bypassed `--sidefx` entirely, because a
  hand-written file is shipped without normalization. Lookups now compare
  directory entries, and a file differing only by case is reported and
  skipped rather than silently used.
- **`hpm check` recognises limited-commercial and non-commercial digital
  assets.** The `otls` scan accepted only `.hda` and `.otl`, so a package
  whose operators are all `.hdalc` was warned as containing no assets at all.
  All six extensions Houdini loads are now accepted — `.hda`, `.otl`,
  `.hdalc`, `.otllc`, `.hdanc`, `.otlnc` — and the warning names them instead
  of claiming only two exist. The `lc` and `nc` variants are ordinary HDAs
  saved under a restricted license.
- **Two doc comments described integrity checks hpm does not perform.** The
  archive extractor claimed archives are "checksum- and signature-verified"
  before extraction, and `RegistryEntry.sig` described the signature as
  covering the checksum rather than the archive bytes that `packer::sign_archive`
  actually signs. Signature verification is still unimplemented; the comments
  and the `docs/security.md` note now agree on that, re-verified at 0.32.0.

## [0.32.0] - 2026-08-26

### Fixed

- **A version released for more than one platform is no longer listed once per
  platform.** A registry answers `/packages/<name>` with one row per *build*,
  and `RegistrySet::get_versions` passed those rows straight through as if
  they were versions, so a package shipping a Windows and a Linux archive had
  every such version appear twice in any version listing. `get_versions` and
  `RegistrySet::search` now collapse a version's builds to one entry,
  preferring the host's build.
- **An unpinned range on a multi-platform package could resolve to another
  platform's archive.** `resolve` for a requirement like `^1` went through
  `highest_matching`, which compares version strings only: given several
  equal-version build rows it kept whichever the registry served last,
  with no host filtering at all. Collapsing builds before the comparison
  means it now sees the host's build, matching what an exact-version
  lookup has always done via `select_build_for_host`.

### Security

- **`anyhow` moved off 1.0.102, which carries RUSTSEC-2026-0190** (unsoundness
  in `Error::downcast_mut()`, patched in 1.0.103). `cargo audit` is clean
  again.

### Changed

- **Breaking (library consumers only): `hpm_core::packer::SigningKey` is now
  `ed25519_dalek` 3.0's type.** It is a public re-export, so anything
  constructing a `SigningKey` to hand to `pack` must move to dalek 3 with us.
  The CLI is unaffected — key files are PKCS#8 PEM either way, and existing
  keys keep working untouched. This is what makes the release a minor rather
  than a patch.
- Dependencies refreshed. `ed25519-dalek` 2.x → 3.0, `base64` 0.22 → 0.23 and
  `petgraph` 0.7 → 0.8 are the semver-major moves; the rest is a lockfile
  refresh within existing ranges. Signatures are byte-identical across the
  dalek bump, now pinned by a known-answer test over a fixed key and message
  so no future crypto or encoding bump can change the wire format unnoticed —
  every `sig`/`kid` already published stays verifiable. The tree lost 42
  crates (350 → 308): dalek 3 drops the old `digest`/`generic-array` chain and
  the second copy of `sha2` that came with it, and refreshing the lock pruned
  duplicate `windows-sys` and `wit-bindgen` trees.
- `petgraph`'s `graphmap` feature is no longer requested. The graph is a
  `DiGraph` and never was a `GraphMap`, so the feature only ever pulled code
  that went unused.
- `hpm-cli` no longer declares `ignore`. It calls `hpm_core::packer`'s
  `build_ignore_rules` and passes the result straight back, never naming the
  crate itself.

## [0.31.1] - 2026-08-05

No functional change over 0.31.0 — the library and CLI behave identically.
0.31.0's macOS binary was never published: a property test generated a path
terminating in `..`, which has no file name, and asserted one anyway, so the
macOS release worker failed on the test rather than on anything it was
testing. The generator now produces the `<scope>/<slug>@<version>` shape an
install actually creates, and the no-file-name case is pinned as its own test.
Use this release rather than 0.31.0 if you are on macOS.

## [0.31.0] - 2026-08-05

### Fixed

- **A package that was already installed when its executable bit went missing
  is now repaired, instead of staying broken forever.** 0.30.2 restores a lost
  executable bit as it *extracts* an archive, which only ever helps content hpm
  is about to extract. A package at a version you already have is never
  extracted again, so an affected install kept its programs at `0644` through
  every later `install`, `sync`, and hpm upgrade — the package's own
  `[scripts]` entry went on failing with `Permission denied (os error 13)` on
  macOS and Linux, and the fix looked like it had done nothing.

  Reusing an installed tree now sweeps it with the same content-driven,
  additive rule (ELF / Mach-O / `#!` and no execute permission → mirror the
  read bits). The sweep runs once per installed version, recorded in a
  `<name>@<version>.exec-modes` file next to the package directory — outside
  the tree, since a package's checksum is computed over its contents.

### Added

- `StorageManager::repair_exec_modes()` sweeps every installed package in one
  call and reports `(swept, repaired)`. For an embedder that wants a user's
  store repaired as part of its own update, rather than whenever something
  next happens to touch a given package. Cheap to call unconditionally — a
  tree already swept costs one small read.
- `exec_mode::mirror_read_bits(mode)` exposes just the widening the repair
  applies (`0o644` → `0o755`, `0o640` → `0o750`). For an embedder about to
  spawn a path its manifest declares as a program: the manifest is proof no
  content sniff can produce, it covers what a sweep structurally cannot reach
  (a dev copy, a file that appeared after the tree was swept), and the widening
  must match the sweep's.

## [0.30.2] - 2026-08-02

### Fixed

- **A packaged program no longer arrives without its executable bit, so
  packages that ship a binary work on macOS and Linux.** `hpm pack` wrote
  every archive entry as `0644` regardless of the file it came from, which
  quietly stripped the executable bit off anything a package ships as a
  program — a `[scripts]` entry pointing at `bin/<platform>/<tool>`, a
  bundled `configure.sh`. Installing such a package produced a tree whose
  own declared programs could not be run: the script failed at spawn with
  `Permission denied (os error 13)` on every Unix host, while the identical
  package worked on Windows, where executability is not a file mode. Pack now
  carries the source file's executable bit into the archive. It is normalised
  to exactly `0755` / `0644` rather than copied verbatim, so the packing
  user's umask cannot change the archive bytes — and therefore the package
  checksum — for an otherwise identical tree.

  Two consequences worth knowing. Existing published archives are unaffected
  until they are re-packed with this version; and because Windows has no file
  mode to read, an archive carrying a Unix program must be packed from a Unix
  host. Per-platform CI that builds each archive on its own worker already
  satisfies this.

- **A symlink in a package's source tree no longer disappears from the
  archive, and a symlink in someone else's archive no longer installs as a
  corrupt file.** Two halves of one gap. Packing tested the link itself rather
  than what it points at, so every symlink was dropped without a word — a
  package laying out `libfoo.so -> libfoo.so.1.2.3`, the ordinary Unix
  convention, simply shipped without `libfoo.so`. A link to a file is now
  packed as a regular entry holding the target's bytes; a link to a directory
  is skipped with a warning (its contents were never walked), and a broken link
  is skipped instead of failing the pack later with an unhelpful message.
  Extracting had the mirror-image fault: zip records a symlink as an entry
  whose payload is the target *path*, flagged only in mode bits nothing
  inspected, so it was written out as a regular file containing a path string.
  Such entries are now skipped, matching what tar extraction already did.
  Skipping rather than recreating the link is deliberate — a link is the one
  entry type that can redirect a *later* entry's write outside the target
  directory, which validating the link itself would not prevent. Since packing
  now resolves links, hpm's own archives never contain one.

- **Install now restores a lost executable bit rather than propagating it.**
  hpm installs from arbitrary hosts — GitHub Releases, SideFX hpack, a
  studio's own bucket — and a great many zip producers drop Unix modes
  entirely, so the problem above is not limited to archives hpm packed.
  Extraction now restores the executable bit on a file whose leading bytes
  identify it as a program (an ELF or Mach-O object, or a `#!` script) when
  the archive declares no execute permission for it. The repair is additive
  and content-driven: a mode the archive does declare is applied untouched, a
  restrictive mode is not widened past its read bits (`0640` becomes `0750`),
  and a file that is not a program is never made executable.

### Security

- Updated two transitive dependencies flagged by `cargo audit`:
  `quinn-proto` to 0.11.16 for
  [RUSTSEC-2026-0185](https://rustsec.org/advisories/RUSTSEC-2026-0185)
  (remote memory exhaustion from unbounded out-of-order QUIC stream
  reassembly, severity 7.5) and `crossbeam-epoch` to 0.9.20 for
  [RUSTSEC-2026-0204](https://rustsec.org/advisories/RUSTSEC-2026-0204)
  (invalid pointer dereference when formatting an invalid pointer).
  Lockfile only — no API change.

## [0.30.1] - 2026-07-27

No functional change over 0.30.0; the hpm binaries are identical. The
v0.30.0 tag's Windows leg went red, so that release published only its
Linux and macOS assets — 0.30.1 is the first 0.30.x carrying all three.

### Fixed

- **The new manual-install conformance test compared paths with the native
  separator and so failed on Windows only.** Houdini reports resolved
  variables with forward slashes on every platform
  (`C:/Users/.../packages/manual-tool`), while `Path::display` uses `\` on
  Windows, so the assertion that the package root resolves to the extracted
  content folder compared `C:/Users/...` against `C:\Users\...`. The
  behaviour under test was correct — the same run shows Houdini 22.0.368
  loading the package, warning about the absent recommended dependency, and
  reporting `Disabled Packages (0)` — only the assertion was wrong. It now
  normalises separators on both sides.

## [0.30.0] - 2026-07-27

### Fixed

- **A manually extracted package with dependencies loaded nothing at all.**
  The `{slug}.json` bundled in a packed archive exists so a user can download
  one archive, unzip it into a Houdini packages directory, and have it work
  without HPM. It listed the package's `[dependencies]` under Houdini's
  `requires`, which is a *hard* gate: for any absent entry Houdini logs
  `Package <dep> is required by <slug> but is either missing, disabled or
  invalid` and then `Package <slug> will be disabled` — so the package
  contributed nothing, no HDAs, no environment, no toolbar. Nothing in that
  path could ever satisfy the entry: there is no resolver, and each
  dependency is a separate download the user has no automated way to obtain,
  so *every* package with a dependency was affected. Dependencies are now
  emitted as `recommends`, which keeps the diagnostic — Houdini warns, naming
  the missing package — while letting what the archive does ship load
  normally. HPM-managed installs are unchanged: they emit neither field,
  because HPM guarantees the dependency is installed before Houdini starts.
  Verified against Houdini 21.0.729, and pinned by a conformance test that
  drives the real generator output through `hconfig`.

- **Packed archives were not actually "usable by Houdini even without HPM" —
  the promise the generated `{slug}.json` exists for.** `hpm pack` zipped
  content flat (`bin/`, `otls/`, … next to `{slug}.json`) while the generated
  json points at `$HOUDINI_PACKAGE_PATH/{slug}/...` — one level down. A user
  extracting the archive into a Houdini packages directory got a package that
  *registers* (env vars set) but loads nothing: every `hpath`/`HOUDINI_PATH`/
  `HOUDINI_DSO_PATH` entry dangled, so OTLs, DSOs, and toolbars were silently
  absent (reported by SideFX for a published package; reproduced headless — flat
  layout registers 0 of the package's 96 SOP operator types, wrapped layout
  registers all 96). Archives now use the Houdini "hpackage" layout the json
  expects: `{slug}.json` at the root next to a `{slug}/` content folder. A
  hand-written `{slug}.json` ships once, at the root. `hpm install` detects
  the new layout, strips the `{slug}/` wrapper (installed trees stay flat,
  `hpm.toml` at the root as before), and skips the root json (HPM generates
  its own package jsons); legacy flat archives and Git-style single-root
  archives extract exactly as before. The pack-time `[[operators]]` asset
  verification resolves declared sources at their prefixed archive paths.

- **`hpm pack --output <dir>` failed when the directory did not exist yet.**
  It aborted with `Package error: failed to create archive
  <dir>/<name>-<version>.zip: No such file or directory (os error 2)` — the
  path in the message being the *archive*, not the missing directory, so the
  error read as "the archive couldn't be written" and gave no hint that a
  `mkdir -p` was all it wanted. This bites release scripts that pack into a
  `dist/` directory on a clean checkout. The output directory is now created
  if absent, and a genuine failure to create it reports that path.

- **A successful package download could fail with a bogus checksum mismatch.**
  Installing or syncing occasionally aborted with `Checksum mismatch: expected
  <...>, got e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855`
  — the second value being the SHA-256 of *no bytes at all*. The archive had
  in fact downloaded correctly; the write to the download cache was only
  queued, not yet on disk, so the verification step that runs immediately
  afterwards read an empty file. The download is now flushed and made durable
  under a temporary name and renamed into place only once complete. This also
  fixes a second, longer-standing problem: a download interrupted partway
  (network drop, process killed) left a truncated file in `~/.hpm/cache/` that
  every later run treated as a complete cache hit, so the package stayed
  broken until the cache was cleared by hand. Partial downloads are no longer
  visible under the final name and can't be mistaken for finished ones.

## [0.29.5] - 2026-07-21

### Fixed

- **Windows release-upload verification still failed after the 0.29.4 fix.**
  The 0.29.4 change (assign the parsed JSON to a variable, then
  `@(...) | Where-Object | Select-Object`) did not actually cure the Windows
  PowerShell 5.1 array handling: `ConvertFrom-Json` emits a JSON array as a
  single non-enumerated object, so wrapping it in `@()` produced a one-element
  array *containing* the asset array, and the name filter leaked the whole
  array through — `$asset.size` was then an `Object[]` and the size check threw
  `Cannot convert ... Object[] ... to Int64`. As on 0.29.3, the upload itself
  succeeded and all three binaries were present on the release; only the
  verification read-back failed. The asset lookup now iterates the parsed
  result with `foreach`, which enumerates a `ConvertFrom-Json` array's elements
  identically on PowerShell 5.1 and 7 and returns a single object.

## [0.29.4] - 2026-07-21

### Fixed

- **Windows release upload reported a false failure when verifying the
  uploaded asset.** Under Windows PowerShell 5.1 an inline
  `ConvertFrom-Json | Where-Object` does not enumerate the parsed array, so the
  post-upload size check read the whole asset list instead of the matching
  asset and failed even though the upload had succeeded (this is why
  `v0.29.3`'s Windows leg went red despite all three binaries being present on
  the release). The asset lookup now assigns the parsed JSON to a variable and
  selects a single match, which enumerates correctly on both PowerShell 5.1 and
  7.

## [0.29.3] - 2026-07-21

### Fixed

- **Re-running a release pipeline could publish a stale binary.** The upload
  step appended `|| true` (Linux, macOS) or wrapped `curl.exe` in
  `try { ... } catch {}` (Windows) so that re-running a tag would survive the
  HTTP 422 GitHub returns for an asset that already exists. That is not
  idempotence: GitHub rejects the upload and keeps the **old** binary, so a
  rerun after a code change republished the previous artifact while reporting
  success. Uploads now delete an existing asset of the same name before
  uploading, and verify afterwards that what landed on the release matches the
  file that was built.
- **The Windows upload step failed the pipeline on a re-run.** PowerShell
  `try/catch` does not catch a native executable's exit code — `curl.exe` sets
  `$LASTEXITCODE` rather than throwing — so the `catch {}` intended to swallow
  the duplicate-asset 422 was dead code and the step exited 1. This is why
  `v0.29.2`'s pipeline showed a Windows failure despite all three binaries
  being present on the release.

## [0.29.2] - 2026-07-20

### Fixed

- **Documentation audit: the registry examples pointed at a domain that no
  longer resolves.** Every doc and doc-comment example used
  `https://api.3db.dk/v1/registry` with the alias `houdinihub`. `api.3db.dk`
  does not resolve at all, so the examples were not merely off-brand — they
  were broken. Replaced throughout with a registry URL that resolves.
- **`--help` referenced `hpm sync`, which was removed in favour of
  `hpm install`.** Fixed in `add --link`'s help text and two internal doc
  comments.
- **`hpm init --houdini`'s help claimed the template default was `>=20.5`;
  it is `^21`.**
- **`docs/security.md` overstated hpm's guarantees.** It listed "unknown
  signer" as a *mitigated* threat and implied installs fail on a bad
  signature. hpm signs but never verifies: no install path reads the
  registry's `sig`/`kid` fields, and SHA-256 is the only integrity check on
  download. The threat is now documented under "Not addressed", with an
  explicit note that verification is the consumer's responsibility.
- **`docs/security.md`'s lockfile example did not match the schema.** It
  showed a `type = "registry"` source; `LockedSource` has only `Url` and
  `Path` variants.
- Corrected `registries.md` (API registries are uncached and searched
  sequentially, not cached and parallel; yank filtering applies to range
  requirements but not exact pins), `python-guide.md` and `architecture.md`
  (the venv content hash is truncated to 16 hex chars, not 12, and hashes
  only names and versions — both files also carried a fabricated hash
  function that never existed), `api-overview.md` (`GlobalDependencyGraph`,
  `ResolvedDependencies`, `ResolvedPackage` and `DEFAULT_SCRIPT_PYTHON` do
  not exist; `CliError` has four variants, not six; exit code 2 is never
  emitted), `testing.md` (the documented CI matrix and proptest regression
  paths were fictional), and `user-guide.md` (`hpm run --project` is not a
  flag, `--bare` emits only `hpm.toml`, `[install].path` and
  `parallel_downloads` are inert, and `prepend` emits a JSON list).

### Added

- `docs/manifest.toml`, so the docs can be assembled into a second site alongside
  the existing mdBook build on Read the Docs. Contributor docs
  (architecture, API overview, testing) are now listed in `SUMMARY.md` too,
  so they render on both sites instead of being silently dropped.

## [0.29.1] - 2026-07-18

No functional change over 0.29.0. The `v0.29.0` tag failed CI and
published no binaries, so 0.29.1 is the first release carrying that
work — see the 0.29.0 entry below for what it contains.

### Fixed

- **The Houdini conformance test no longer pins its fixtures to Houdini
  21.x, which had been blocking every release since 0.28.0.** The test
  builds fixture packages with `PackageManifest::new`, which defaults
  `[compat].houdini` to `^21`; that lowers to an `enable` clause excluding
  Houdini 22, so Houdini skipped the fixture manifests entirely and only
  the never-gated project overrides manifest contributed. The env-merge
  assertions then failed with a diff that looked like broken merge
  semantics but meant "the fixtures never loaded".

  The build workers carry both Houdini 21 and 22 and the test targets the
  newest, so this failed in CI while passing on a developer machine with
  only Houdini 21 installed. Because all three `build-*` workflows declare
  `depends_on: check`, the failure skipped every platform build — v0.28.0,
  v0.28.1 and v0.29.0 were all tagged without producing binaries.

  Houdini's env merging is identical across 21 and 22; this was never an
  hpm emission bug. Verified by running the same emitted manifests through
  `hconfig` on 21.0.729 and 22.0.368. The fixtures now declare `>=20`, and
  a guard reports "package manifests did not load" instead of a misleading
  value diff if this regresses.

## [0.29.0] - 2026-07-18

### Changed (breaking)

Behavioral, for everyone:

- **A dependency's `registry = "<name>"` pin now constrains resolution.** A
  manifest that pins a registry previously resolved across all of them, so a
  package could have been coming from a different registry than the pin
  names. After upgrading, such a dependency resolves only from the pinned
  registry and fails if it is not there — which is the point, but it can turn
  a previously "working" install into an error that was always misconfigured.
  Pinning a registry that is not configured is likewise now an error.

- **Houdini manifests are named `<creator>.<slug>.json`.** Migration is
  automatic (see Fixed), but it happens on the next `hpm install` per
  project, not at upgrade time.

Library API, for embedders (the desktop client):

- `ProjectPaths::package_manifest_path` takes `&PackagePath` instead of
  `&str`, so a caller cannot pass something that is not a package
  identifier. Call sites pass `&pkg.manifest.package.path`.
- `StorageError` gains a `GlobalLedger` variant; exhaustive matches need a
  new arm.
- `HoudiniRange::matches_version` takes a third `build: Option<u32>`
  argument (new in this release, but noted since it is public).

### Fixed

- **`hpm clean --python-only` no longer proposes deleting every venv on the
  machine, including in-use ones.** `VenvMetadata.used_by_packages` was
  never written by any production code path — `add_package_reference` had no
  callers outside a proptest — so the "is this venv still used?" check
  compared the active package list against a permanently empty vec, matched
  nothing, and classified every venv as orphaned. Venv creation now records
  the packages that contributed Python dependencies, and a venv with no
  recorded owners is kept rather than collected, since empty means
  "provenance unknown" (a per-script venv, or one created by an earlier hpm)
  rather than "unused".

  A venv with no recorded owners cannot be matched against the installed set
  at all, so it is collected only once it has been idle for 30 days. That
  covers both `[scripts]` venvs (which belong to a script, not a package) and
  venvs created by earlier hpm versions, without deleting anything in active
  use. Collecting a venv is never destructive — it is a content-addressed
  cache, rebuilt on demand — so this only trades rebuild time against disk.

  Owner references are scoped (`creator/slug@version`). The previous
  comparison used the bare slug, which would have let an unrelated package
  sharing a slug keep another creator's venv alive once the list was
  populated.

- **Houdini manifests are now named `<creator>.<slug>.json` instead of
  `<slug>.json`.** The slug alone is not a unique package identifier, so
  two dependencies from different creators sharing a slug (`creator-a/tools`
  and `creator-b/tools`) wrote the same file and the second install silently
  overwrote the first — Houdini loaded only one of the two packages, with no
  error. `.` separates the segments because both may contain `-`, which
  would make a `-` join ambiguous (`a-b/c` vs `a/b-c`).

  Migration is automatic: manifests written by an older hpm under the bare
  slug name are cleared by the existing stale sweep on the next `hpm install`
  and rewritten under the new name. No action required, but note the sweep
  only runs on install, so run `hpm install` once per project to clear the
  old files rather than leaving both names present.

- **`hpm remove` now actually deletes the dependency's Houdini manifest.**
  It built the path from the scoped dependency key, producing
  `.hpm/packages/<creator>/<slug>.json` — a nested path that never exists —
  so the removal was a silent no-op. It only appeared to work because the
  command re-syncs afterwards and the stale sweep caught the file.

- **A dependency's `registry = "<name>"` pin is now honoured.** The field
  parsed and round-tripped through `hpm.toml`, but nothing ever read it:
  every registry dependency resolved first-match-wins across the whole
  configured set. A manifest that pinned one registry could therefore be
  served the package from a different one, silently, with no diagnostic.
  Resolution, install, and `hpm update` now consult only the named
  registry, and pinning an unconfigured name is a hard error instead of a
  fallback to the rest of the set.

### Added

- **`hpm global add|list|remove`** — install a package into Houdini's user
  preferences directory so it loads in every session of one Houdini version,
  with no project and no launcher wiring. Resolution goes through the
  configured registries exactly like `hpm add`, including `--registry` pins,
  and the emitted manifest is byte-identical to what a project install
  produces.

  `--houdini <X.Y>` is required rather than detected: hpm has no Houdini
  installation discovery, and the preferences directory is per-version, so a
  guess could write where Houdini never looks. `HOUDINI_USER_PREF_DIR` is
  honoured when set, with `__HVER__` expanded as Houdini expands it.

  Houdini's user `packages/` directory is not hpm's — it holds files from
  SideFX, other tools, and the user. So unlike a project install, which owns
  its output directory and sweeps unrecognized files from it, `hpm global`
  never scans that directory to decide what to delete. Installs are recorded
  in a ledger at `~/.hpm/global/houdini-<X.Y>.json`, and removal deletes only
  the exact file the ledger records writing.

  The ledger is also a `hpm clean` GC root. A globally installed package
  belongs to no project, so the project-rooted mark-and-sweep would otherwise
  classify it as unreferenced and delete its store directory while the
  manifest kept pointing at it. An unreadable ledger aborts `hpm clean`
  rather than being read as "nothing is installed globally".

  A package whose `[compat].houdini` excludes the target version is rejected
  before anything is written; installing it would emit a manifest whose
  `enable` expression is false, which Houdini ignores silently.

  Scope of this first cut: public packages only (the standalone CLI has
  nowhere to store credentials, so it resolves anonymously), and no
  `hpm global update` — with no manifest to rewrite, updating is
  `hpm global add` at the new version, which replaces the entry in place.

- **`hpm add --registry <name>`.** Resolves from a single configured
  registry and records the pin in `hpm.toml`. Previously `hpm add` always
  wrote `registry = None`, so a pin could only be created by editing the
  manifest by hand. Not valid alongside `--path`. An unpinned `hpm add` is
  unchanged: it still resolves across the whole set and stays unpinned,
  since recording whichever registry answered first would silently narrow
  future resolution.

## [0.28.1] - 2026-07-15

### Fixed

- **`method = "set"` now emits a flat string, so it overwrites
  path-registered variables instead of appending onto them.** Houdini
  seeds path-registered variables (OCIO, `PYTHONPATH`, `HOUDINI_*_PATH`)
  flat-first from its own `$HFS/packages/*.json` and then treats them as
  always-merge-able, so hpm's previous list-form `replace` for `set`
  *appended* onto the seed (e.g. OCIO became `builtin;project`), which
  crashed Main Preferences on H22.0.367. A `set` value is now written as
  a bare string that overwrites the seed cleanly and
  load-order-independent — which is what `set` promises. `prepend` /
  `append` still emit single-element lists (they must stay merge-able).
  A genuinely conditional `set` (`{ when, set }` list) still lowers to
  list-form `replace`, since Houdini's conditional-object array cannot be
  a flat string. Verified against real Houdini (H21.0.729 / H22.0.367).

## [0.28.0] - 2026-07-13

### Removed (breaking)

- **Pre-0.16 ("Manifest 1.x") manifest support and `hpm migrate`.** The
  read-side compatibility was scheduled for removal in 0.20.0 and is
  gone; old-format manifests now fail with a normal parse error.
- **Git registry flat-name index layout.** Only scoped `creator/slug`
  index paths resolve; a non-scoped package name is an error.
- **Bare-OS registry platform tags (`"LINUX"`, `"WINDOWS"`).** These
  carried a silent x86_64 assumption; only canonical arch-suffixed tags
  (and `universal`) are recognized. Verified against a live
  registry: all current and historical entries already use
  canonical tags.
- **`-p/--package` manifest flag.** The manifest path is `-m/--manifest`
  on every command (add, remove, update, list, install, build, audit).
- **Lockfile format-version gate and never-populated lockfile fields**
  (per-dependency `dependencies`, python `checksum`/`source`/`markers`).
  Old lockfiles containing them still parse.
- **Dead API surface**: `ConfigBuilder`, `ConfigError` alias,
  `hpm migrate`, the unused progress-bar framework, and ~30 other items
  with no callers (net -730 lines).

### Changed (breaking)

- **Unknown fields and sections in `hpm.toml` are now parse errors**
  (`deny_unknown_fields`); a misspelled section no longer vanishes
  silently.
- **Config files are layered as presence-aware overlays.** Each layer
  (user, project) overrides exactly the values it sets; a project
  config that omits a section no longer resets it to defaults, setting
  only `storage.cache_dir` works, and a custom `storage.home_dir`
  re-derives its sub-directories. `hpm registry add/remove` edit the
  user config file directly instead of re-dumping the resolved config.
- **Silent degradations are now hard errors**: malformed user config,
  a registry that cannot be constructed, a failed `git pull` (no more
  silently serving the stale cache), a corrupt git-registry cache,
  pack-time Houdini package.json or asset-index failures, and a failed
  post-remove lock regeneration.
- **`DependencySpec::Simple` merged into `Registry`.** The
  `pkg = "1.0.0"` shorthand still round-trips byte-for-byte.
- **Typed errors in hpm-core**: the python subsystem and script runner
  return `PythonError`/`ScriptRunError` instead of `anyhow::Error`;
  `RegistrySet::from_configs*` returns `Result`; `RegistryEntry.platform`
  is a typed `PlatformTag`; `Condition.os`/`install_source` are enums.
- **`--output` is never silently ignored**: commands honor JSON output
  (list, check, update, search, pack) or reject non-human formats with
  a clear error; `hpm check -q` now reports failures on stderr.

### Added

- **Archive checksum verification on install.** Registry downloads are
  verified against the entry's `cksum` before extraction; a corrupt
  cached archive is removed and the install fails with a checksum
  mismatch instead of installing tampered bytes. Entries without a
  checksum install with a warning.
- **Git registries now perform host-platform build selection**, matching
  the API registry: host build first, then `universal`, else a
  no-compatible-build error.
- `hpm search` reports registries that were unreachable instead of
  silently returning partial results.

### Fixed

- **Installs no longer silently skip unreadable files** during the copy
  into the package store; walk errors abort the install.
- **A malformed project `[compat]` no longer silently drops the Houdini
  version** used for Python ABI selection (which could pin a venv to
  the wrong CPython).
- **Checksums are always computed from the actual tree.** The on-disk
  `.hpm-checksum` cache (never invalidated, so silently stale) is gone,
  and one shared tree hasher backs both install-time recording and
  lockfile verification.
- **`hpm add`/`remove`/`update` preserve comments and formatting** in
  `hpm.toml` (formatting-preserving `toml_edit` editing, atomic writes).
- **`hpm add` without a version now picks the highest non-yanked semver**
  instead of relying on registry response order.
- **One default Python version (3.11)**: bare resolution previously
  defaulted to 3.9, which the Houdini ABI mapping refuses and could pin
  an ABI-mismatched venv.
- `hpm build` and `hpm pack` share one staging walk and can no longer
  disagree on what ships where.
- **Project `[runtime]` `append`/`prepend` overrides no longer clobber the
  package values they were meant to extend.** Houdini only honors `method`
  on a custom (non-registered) variable when the variable's first
  definition uses a JSON list value; with the flat strings hpm emitted,
  every later entry silently overwrote the variable (`WARNING: var X
  overwritten`), so the override — emitted last — won everywhere. The
  0.19.0 override fix appeared to work because it was validated on
  `PYTHONPATH`, a registered path variable where methods work regardless.
  Every emitted value is now a single-element JSON list, making all hpm
  variables mergeable. Verified against a real Houdini (21.0.688 /
  21.0.729) with a new license-free `hconfig` conformance test.
- **`method = "set"` now emits Houdini's `replace`.** Houdini has no `set`
  method (`WARNING: Unsupported method value: set`); it only appeared to
  work because flat strings overwrote anyway.
- **Conditional `[runtime]` values now deliver the documented first-match
  semantics.** Houdini applies *every* matching element of a
  conditional-object array, not the first match, so emitted branches are
  now compiled mutually exclusive — each branch's expression AND-s on the
  negation of every earlier branch (by comparison-flipping joined with
  `or`; the expression grammar has no `not`).
- **Unconditional conditional branches (`when = {}` fallbacks and
  `install_source`-only gates) actually apply now.** They were emitted as
  `{"true": value}`, but Houdini's expression grammar has no boolean
  literals — that object silently defines a stray variable named `true`
  instead. A leading unconditional branch now collapses the value to a
  plain (list) value, and a trailing fallback's expression is exactly
  "no earlier branch matched". In particular the canonical HDK pattern
  (dev-gated build path plus published `dso/` fallback) now works: a dev
  install gets exactly the build path, a registry install exactly the
  fallback.
- **`=` version comparators (`houdini = "=21"`) parse.** They were
  documented as an alias of `==` but fell through to the bare-version
  parser and errored.
- **Generated package files no longer draw `WARNING: Unsupported value
  for requires` (and friends) from Houdini.** Absent optional fields are
  omitted instead of serialized as `null`.

### Changed

- **Project `[runtime]` entries are emitted once, in a dedicated
  `~hpm-project-overrides.json`.** Houdini processes package files in
  byte-wise ascending filename order and `~` sorts after every slug
  character, so the overrides manifest always applies last: an
  `append`/`prepend` override lands after (or before) *all* package
  contributions and is applied exactly once, no matter how many packages
  declare the same variable (previously it was emitted into every
  declaring package's file). Consequences: a project `[runtime]` entry now
  takes effect even when no package declares the variable, and
  `$HPM_PACKAGE_ROOT` in a project-level entry — which has no owning
  package — is passed through with a warning instead of being substituted
  against an arbitrary package.

### Added

- **License-free Houdini conformance test.** Generates real package files
  and asserts the values a real Houdini resolves, via
  `HOUDINI_PACKAGE_VERBOSE=1 hconfig`. Auto-discovers the install (`$HFS`,
  then platform-standard locations) and skips when none is found;
  `HPM_REQUIRE_HOUDINI=1` (set in the CI check pipeline) turns the skip
  into a failure. A model-based property test additionally runs randomized
  emission output through an executable model of the verified Houdini env
  semantics.

## [0.27.1] - 2026-07-08

### Fixed

- **Concurrent dev launches of the same path dependency no longer fail with
  `PackageInUse`.** Dev (path-dep) copies are now content-addressed: a copy
  installs into `_dev/<slug>@<version>/<source-hash>/` and the generated Houdini
  manifest points `hpath` there, instead of clearing and recopying one shared
  `_dev/<slug>@<version>/` directory in place. A rebuild writes a new hash
  directory while a concurrently-running Houdini keeps mapping the one it was
  launched from, so nothing is ever removed out from under a live process. This
  eliminates the Windows `ERROR_ACCESS_DENIED` (`os error 5`) hard-failure that a
  second open session triggered during the rebuild-then-relaunch loop, and makes
  overlapping dev sessions of the same package safe on all platforms. An
  unchanged workspace resolves to the existing hash directory and is reused
  untouched.

### Changed

- **`hpm clean` reclaims superseded dev copies.** With copies now
  content-addressed, each rebuild leaves a directory behind; cleanup prunes every
  hash directory except the current source's for a still-referenced install
  (whole containers are still removed for orphaned installs). Reclamation is
  best-effort and expects Houdini sessions to be closed — a copy still mapped by a
  live process is skipped rather than force-removed. The internal `.hpm-devsrc`
  fingerprint sidecar and content-digest freshness check are removed, superseded
  by the content-addressed layout.

## [0.27.0] - 2026-07-07

### Added

- **`HPM_HOUDINI_MAJORS` is now part of the `hpm build` prepack environment.**
  A package that builds one native artifact per Houdini major (a compiled USD
  resolver, say) can restrict the matrix by reading this variable: space-separated
  major numbers (e.g. `21 22`), unset/empty meaning "build the full declared
  matrix". `hpm build` sets it from a new `--houdini-majors` flag and forwards
  the value verbatim without interpreting it. When the flag is omitted an
  `HPM_HOUDINI_MAJORS` already present in the environment passes through
  unchanged, so an out-of-process producer (e.g. a desktop launcher that
  discovers the machine's installed majors) can set it while an explicit
  `--houdini-majors` still overrides. This promotes the previously ad-hoc,
  unprefixed `HOUDINI_MAJORS` convention into the first-class `HPM_*` build-env
  contract alongside `HPM_BUILD_PROFILE` and `HPM_PLATFORM`.

## [0.26.3] - 2026-07-04

### Fixed

- **Dev launches of a native path dependency no longer fail with `os error 5`
  when another Houdini is open.** A copy-mode path dep (including a `link = true`
  native package, which is installed as a copy) was cleared and recopied on
  every sync. For a native package the copy holds the DSOs a concurrently-running
  Houdini has memory-mapped, so on Windows the removal step failed with
  `ERROR_ACCESS_DENIED` and surfaced as "Package `<name>@<version>` is in use by
  another process" — even when the package content was unchanged and the user
  simply had a sibling Houdini open. Dev copies now record a fingerprint of the
  source workspace (relative path + length + mtime per file) in a `.hpm-devsrc`
  sidecar; a re-sync whose source is unchanged skips the clear-and-recopy
  entirely, matching the "already installed" short-circuit the registry/URL
  specs already had. A genuinely changed workspace still recopies, and a truly
  loaded, changed DLL still reports `PackageInUse` (you can't overwrite a mapped
  binary). Linux/macOS were never affected — open files unlink cleanly there.

## [0.26.2] - 2026-07-02

### Fixed

- **Link-mode dev installs no longer break in-place native (DSO) rebuilds.**
  A path dependency installed with `link = true` (`hpm add --path --link`, or a
  `{ path, link = true }` spec) that declares concrete `[compat].platforms`
  (anything other than `universal`) is now installed as a copy instead of a
  symlink/junction. Previously the junction made the workspace build output the
  same physical file Houdini had memory-mapped, so rebuilding the DSO/DLL while
  a session started from that dev install was running failed with Windows
  `LNK1104` / `ERROR_SHARING_VIOLATION`. Link-mode buys nothing for native code
  (a mapped DSO needs a relaunch to reload regardless), so native packages are
  transparently copied; the rebuilt binary is picked up on the next dev launch.
  Pure-data / pure-Python / `universal`-only link installs are unaffected and
  keep live-edit behavior.

## [0.26.1] - 2026-06-30

### Changed

- **`script_run::ScriptSink` now requires `Send`** (`pub trait ScriptSink:
  Send`). Lets embedders drive `run_prepack` / `run_script` from a
  multi-threaded executor (e.g. a Tauri application awaits the runner
  inside `tauri::async_runtime::spawn`, which requires `Send + 'static`
  futures). Every real sink is already `Send`, so this is a no-op for existing
  implementations including the CLI's `Console` sink.

## [0.26.0] - 2026-06-30

### Added

- **Shared `[scripts]` runner in `hpm-core` (`script_run` module).** The
  prepack/script-running loop that previously lived only in the `hpm` binary is
  now a library entry point: `run_prepack`, `run_script`, and `prepare_script`,
  parameterized over a `ScriptSink` (spawn + diagnostics). Embedders that build
  install images out-of-process can run a package's scripts through the exact
  same env contract (`HPM_PACKAGE_ROOT`, per-script venv, `package-env`,
  `PATH`/`VIRTUAL_ENV`/`PYTHONPATH`) as `hpm run` / `hpm build`, instead of
  re-composing it and drifting. The CLI's `hpm run` and `hpm build` prepack now
  both route through it.

### Changed

- **Prepack scripts now go through the full script-env composition.** As a
  side effect of the shared runner, table-form `[scripts]` used as `prepack`
  steps get their per-script uv interpreter on `PATH` like any other `hpm run`
  script. No manifest or CLI-behavior change for existing packages.

## [0.25.0] - 2026-06-29

### Added

- **`hpm pack --verify-assets`.** Fails the pack (and deletes the produced
  archive) when any `[[operators]]` `source` is missing from the archive,
  instead of only warning. Recommended in CI so a package never publishes an
  asset index that advertises a file it doesn't ship.
- **Per-platform `[[operators]]` `source`.** `source` may now be a
  platform-keyed table (mirroring `[stage.platform.*]`) as well as a single
  path, so a DSO operator whose binary differs per platform
  (`.so`/`.dll`/`.dylib`) declares one entry per platform. Each per-platform
  pack resolves and emits the concrete path for the platform it targets;
  operators not shipped for that platform are omitted from its index. Keys are
  validated against `[compat].platforms`.

### Changed

- **`[[operators]]` `hdk` kind renamed to `dso`.** The kind value now names the
  shipped file artifact — `dso` parallels `hda` and matches Houdini's own
  `dso/` plugin directory — rather than the HDK toolkit used to build it. The
  emitted asset `kind` in `hpm pack --json` changes accordingly
  (`hdk_operator` → `dso_operator`). The `[[operators]]` index is new in 0.24.0
  and not yet consumed by any registry, so this is a safe rename.

## [0.24.0] - 2026-06-29

### Added

- **Package asset index from `hpm pack`.** Authors can declare the operators
  (node types) their package bundles in a new `[[operators]]` manifest array
  (`kind = "hda"|"hdk"`, `type_name`, `category`, plus optional `label`,
  `tab_submenu`, `icon`, `source`). `hpm pack --json` now emits these as an
  `assets` array alongside the existing checksum/signature fields, so a
  registry can offer node-level search ("which package ships an
  `rbd_configure` SOP?") without ever downloading or opening an archive. Pack
  warns when a declared `source` file is missing from the produced archive.
  HPM uses author declarations rather than parsing HDA/DSO files because the
  HDA container format is officially undocumented and may change between
  Houdini versions, and a compiled DSO does not expose operator names offline.

### Fixed

- **Diagnostic logs no longer pollute stdout.** Tracing output and the
  `hpm check` spacer lines now go to stderr, so machine-readable output is
  clean: `hpm pack --json` (and any `--output json*` command) emits only its
  JSON payload on stdout. Previously the pre-pack check logged `[OK]` lines and
  blank spacers to stdout ahead of the JSON, forcing consumers to parse the
  last line.

## [0.23.0] - 2026-06-25

### Added

- **Optional `label` and `description` metadata on table-form `[scripts]`
  entries.** Package authors can attach a human-readable display name and a
  one-line summary to a script, for tools that present a package's scripts to
  end users (menus, buttons, tooltips). The fields are purely informational —
  HPM never acts on them (`hpm run` ignores them; `hpm check` only echoes them
  back) — and are omitted from round-tripped manifests when unset. Consumers
  fall back to the entry key when `label` is absent.

## [0.22.2] - 2026-06-16

### Fixed

- **`hpm run` no longer passes script arguments with literal quotes on
  Windows.** Forwarded args (e.g. `hpm run task -- foo 1001 1010`) arrived in
  the script's `sys.argv` wrapped in extra double quotes — `1001` became the
  6-character string `"1001"` — which broke any script that parses its args
  (int conversion, `argparse`, path opening). The args were quoted once for
  the shell and then re-escaped a second time by Rust's command spawner, so
  the quotes survived into the child's argv. The Windows command line is now
  built verbatim and handed to `cmd /S /C` so the per-arg quoting reaches the
  child unchanged. Affects all script execution, including `package-env`
  scripts.

## [0.22.1] - 2026-06-16

### Fixed

- **Package archives are now byte-for-byte reproducible.** `hpm pack`
  stamped each zip entry with the current time, so repacking an unchanged
  tree could produce a different archive — and a different checksum —
  whenever two packs straddled the 2-second MS-DOS timestamp boundary. This
  intermittently broke the determinism the package checksum relies on (it
  surfaced as a Windows CI test failure). Entry timestamps are now pinned to
  a fixed epoch.

## [0.22.0] - 2026-06-16

### Added

- **`package-env = true` for `[scripts]` entries.** A script can now opt
  into running inside the package's full resolved environment instead of an
  isolated per-script venv. `hpm run <script>` then builds the same
  environment `hpm install` materialises for Houdini — a merged uv venv
  resolved from `[python_dependencies]` across the project and its installed
  dependencies, with every package's `python/` on `PYTHONPATH` — so a script
  that ships in the package (e.g. a render-farm task) can import the package
  and its deps without re-implementing the venv/deps/PYTHONPATH dance. The
  interpreter is the project's Houdini-mapped CPython (a per-script `python`
  is ignored); any `requirements` on the entry are layered on top. Resolved
  read-only from `hpm.lock` + the global store, so it never fetches packages
  or rewrites generated Houdini manifests; run `hpm install` first.

## [0.21.0] - 2026-06-15

### Added

- **`hpm registry add --if-not-exists`.** Adding a registry whose name
  already exists is still an error by default, but `--if-not-exists` turns
  that into a no-op (exit 0) so provisioning scripts can re-run safely.

### Fixed

- **`hpm install` now surfaces the real reason a dependency failed to
  resolve**, instead of collapsing every cause into a generic
  `Failed to sync project dependencies`. The CLI prints the full error
  chain, so the three common failures read distinctly:
  - No registries configured: `Cannot install <pkg> <ver>: no package
    registries are configured. Run 'hpm registry add <url>' to add one.`
    (Previously the install/sync path resolved against an empty registry
    set and reported a misleading "not found".)
  - Package/version not found: `Failed to resolve <pkg> <ver> from
    registry: Version '<ver>' of package '<pkg>' not found in registry`.
  - The full cause chain is also included in `--output json` error output,
    which previously emitted only the category label (`Package error`).

## [0.20.0] - 2026-06-11

### Added

- **Build profiles for `hpm build`.** A second axis orthogonal to
  `--platform`, for packages whose native binaries can be built more than
  one way — typically an optimized `release` (the default) and a
  symbol-bearing `debug` variant for attaching a debugger to an HDK plugin.
  - `hpm build --profile <name>` (default `release`). The selected profile
    is exposed to `[stage].prepack` scripts as `HPM_BUILD_PROFILE`, so one
    script can do `cmake --build --config $HPM_BUILD_PROFILE` instead of
    duplicating per-build-type scripts. The resolved target platform is
    exposed alongside it as `HPM_PLATFORM`. Both are set only on the
    `hpm build` prepack path, not for a standalone `hpm run`.
  - Optional `[stage.profile.<name>]` manifest tables make a profile build
    reproducible from `hpm.toml`. A profile layers its own
    `prepack`/`include`/`exclude`/`place` rules onto the base `[stage]`:
    `prepack` replaces the base when non-empty, `include`/`exclude` append,
    and per-platform `place` rules append (so e.g. the `debug` profile can
    ship Windows PDBs alongside the DSO). Profile platform keys validate
    against `[compat].platforms` like the base `[stage.platform.*]` tables.
  - `hpm pack`, archive naming, and the registry format are unchanged;
    profile selection is a build-time concern only.

## [0.19.1] - 2026-06-10

### Fixed

- **Houdini 20.5 now maps to Python 3.11, not 3.10.** SideFX's Houdini
  20.5 platforms page states the main builds are built against Python
  3.11, with a Python 3.10 build available only as a separate download.
  HPM was mapping 20.5 to the alternate 3.10 interpreter, so for a stock
  20.5 install it resolved dependencies and built venvs against 3.10
  while the embedded interpreter was 3.11 — risking wheel/ABI mismatches
  at import time inside Houdini. `map_houdini_to_python_version` now
  returns 3.11 for 20.5+.
  Source: https://www.sidefx.com/docs/houdini/news/20_5/platforms.html

## [0.19.0] - 2026-06-02

### Fixed

- **Project `[runtime]` `append`/`prepend` overrides now combine with the
  package value instead of replacing it.** When a project's `[runtime]`
  override targeted a key that an installed package also declared, HPM
  took the project's entry wholesale (`project_override.or(pkg_entry)`),
  dropping the package's own contribution. This made `method = "append"`
  and `method = "prepend"` behave exactly like `set` — picking either in
  the project config silently overrode the package-provided value (most
  visibly `PYTHONPATH`). The override loop in
  `create_houdini_package_with_python` now branches on the override's
  method: `set` still replaces, while `append`/`prepend` emit the
  package's original entry first and then the project's entry into the
  generated `package.json`, so Houdini merges them in load order with the
  requested method.

### Changed

- **Behavior change for existing projects.** Any project that set an
  `append`/`prepend` `[runtime]` override expecting it to *replace* the
  package value will now combine instead. Switch such overrides to
  `method = "set"` to keep the old replace behavior.

## [0.18.1] - 2026-06-01

### Fixed

- **One corrupt cached manifest no longer wedges the whole CAS.** A
  package cached with an invalid platform (the real-world trigger was
  `macos-universal`, which is not a valid `Platform`) made
  `PackageManifest::from_path` return a parse error.
  `StorageManager::parse_installed_package` propagated that `Err` up
  through `collect_installed_packages` -> `list_installed`, aborting the
  entire listing. Because reconcile, `hpm_list_packages`, env-var
  discovery, and project sync/launch all funnel through
  `list_installed()`, a single broken cached package broke all of them —
  even for projects that did not depend on it. A malformed manifest is
  now warned and skipped (mirroring the existing not-found skip), so the
  rest of the store stays usable and the broken package simply will not
  resolve from CAS.

## [0.18.0] - 2026-05-29

### Added
- **Backwards-compatible reading of pre-0.16 (`Manifest 1.x`)
  `hpm.toml` files.** The 0.16.0 "Manifest 2.0" rename
  (`[houdini]` -> `[compat].houdini`, `[env]` + `[dev.env]` ->
  `[runtime]`, `[native]` -> `[compat].platforms` + `[stage]`,
  `[scripts.platform.<os>]` -> conditional `cmd`) meant the new parser
  silently dropped the old top-level sections — a package published with
  the old schema would install with its Houdini range, env vars, and
  native placement gone. Old-format manifests are now detected and
  converted to the current shape on load (transparently, so installs of
  already-published packages keep working), with a deprecation warning
  pointing at `hpm migrate`. Read-side legacy support is removed in
  **0.20.0** (`hpm_package::LEGACY_MANIFEST_SUNSET`).

- **`hpm migrate` command.** Rewrites a pre-0.16 `hpm.toml` to the
  current schema in place, backing the original up as `hpm.toml.bak`.
  `--stdout` previews the result without writing; `--check` reports
  whether migration is needed (non-zero exit if so) and writes nothing —
  useful as a CI gate. The `[native]` -> `[stage]` step is best-effort:
  the old `files` globs were filters, while `[stage.platform].place`
  rules need a destination, so the derived `to` paths are flagged for
  review both in the terminal and as a comment block atop the rewritten
  file.

## [0.17.1] - 2026-05-28

### Fixed

- **Windows `_dev/` install handling.** `is_link_entry` propagated
  `ERROR_NOT_A_REPARSE_POINT` (Windows error 4390) from
  `junction::exists` as a hard IoOp, breaking every code path that
  inspected a `DevCopy` install (plain directory, not a junction).
  Symptoms on Windows: dev installs never showed up in orphan
  detection (`cleanup_comprehensive_reports_dev_orphans`,
  `unreferenced_dev_install_is_orphan`,
  `unresolvable_path_dep_does_not_block_cleanup`), and switching a
  dev install from copy to link raised an IoOp instead of replacing
  the entry. Regression introduced when 0.17.0's `b756c36 refactor:
  remove silent-fallback patterns that hid bugs` tightened the prior
  `junction::exists(path).unwrap_or(false)` into a propagating call —
  the tightening dropped a legitimate negative answer along with the
  failure cases. Fix: match on `junction::exists`, route 4390 to
  `Ok(false)`, propagate everything else. Linux and macOS were never
  affected.

## [0.17.0] - 2026-05-28

### Added
- **`hpm check` warns when a native-binary package leaves its Houdini
  range unbounded above.** A package declaring `[compat].platforms`
  ships DSOs whose ABI is coupled to one Houdini major; an unbounded
  range like `">=21"` lets the package install cleanly on a newer
  Houdini and then crash at load. The warning suggests either a
  bounded form (`"^21"`) or an explicit tested range
  (`">=20.5, <22"`). Pure-data / pure-Python packages (no
  `[compat].platforms`) are unaffected.
- **`hpm-cli` now exposes a library target.** `Cli`, `Commands`,
  `ColorChoiceArg`, `OutputFormatArg`, `RegistryAction`, and the
  dispatch entry `pub async fn run() -> ExitCode` live in
  `hpm_cli` so integration tests and embedded hosts can drive the
  CLI without spawning the binary. The `hpm` binary is now a six-line
  `#[tokio::main]` wrapper.
- **`hpm_package::ValidationLevel` / `ValidationReport` lift the soft
  publish-quality checks out of `hpm check`.**
  `PackageManifest::validate()` still returns the first structural
  error; the new `validate_with(level)` returns a report that
  separates errors from advisory warnings. `Publish` level adds
  warnings for missing `description`, `authors`, `keywords`, and
  `[compat].houdini`. `hpm check` now consumes the report; future
  `hpm publish` can promote those warnings to errors.
- **`hpm_package::IoOp` shared across error enums.** Every
  IO-shaped variant in `StorageError`, `ProjectError`, and
  `DiscoveryError` collapses to a single `Io(IoOp)` carrying
  `{ op, path, source }`. The verbose
  `.map_err(|e| DirectoryRead(e.to_string()))` pattern is replaced
  by `IoOp::wrap("read directory", &path, e)` at call sites; the
  underlying `io::Error` is preserved as `#[source]` for chain
  walkers.

### Changed
- **`hpm init` default `[compat].houdini` is now `"^21"`** (Houdini
  21.x only) instead of `">=20.5"`. The previous default left the
  upper bound open, which is the wrong default for any package that
  ships native binaries. Authors of pure-data packages can widen the
  range explicitly after `hpm init`.
- **`PackageManifest` collection fields drop `Option`.** `dependencies`,
  `python_dependencies`, `runtime`, `registries`, `compat`, `stage`,
  and `scripts` are now bare collections / section structs with
  `#[serde(default, skip_serializing_if = ...)]`. An absent TOML
  section and an empty one round-trip to the same in-memory
  representation, which is what every caller already assumed.
  `PackageInfo.authors`, `keywords`, and `categories` similarly drop
  the `Option<Vec<_>>` wrapper. **API break:**
  `PackageManifest::new` now takes `authors: Vec<String>` instead of
  `authors: Option<Vec<String>>`; pass `Vec::new()` for the no-authors
  case. Callers matching on these fields no longer pattern-match `Some`/
  `None` — read the collection (or section) directly and check
  `is_empty()` / `is_none()` on inner `Option<_>` fields where they
  remain.
- **`[compat].platforms` is now `Vec<Platform>` instead of `Vec<String>`.**
  Unknown identifiers (`"linux-arm64"`, `"macos-universal"`, etc.) are
  rejected at TOML parse time by `Platform`'s `TryFrom<String>` rather
  than bubbling out of a separate validate pass.
- **`StorageManager` install methods renamed for clarity:**
  `install_from_path` → `install_into_cas`, `install_from_path_dev`
  → `install_as_dev_copy`, `install_from_path_dev_link` →
  `install_as_dev_link`. The path source is the same in all three;
  the renames highlight the dimension that actually varies (CAS vs
  `_dev/` and copy vs link).
- **Type renames in `hpm-package`:** `EnvValueSpec` → `EnvValue`,
  `EnvValueVariant` → `EnvValueBranch`, `WhenSelector` → `Condition`,
  `compile_when` → `compile_condition`. The serde-facing `when`
  field name in `hpm.toml` is preserved — no manifest schema change.
- **`relative_path_to_forward_slash` moved from `hpm-core::path_util`
  to `hpm-package::path_util`.** Path normalization for archive
  entries, content hashes, and glob matching is now part of the
  package-format layer; hpm-core depends on it rather than owning it.
- **`DependencyError::StorageRead(String)` is now
  `Storage(Box<StorageError>)`** carrying the typed source error, and
  `StorageError::ProjectDiscovery(String)` is now
  `ProjectDiscovery(#[from] DiscoveryError)`. Callers can now match
  on the underlying error type instead of inspecting a stringified
  display.

### Internal
- **Source files split for readability.** `hpm-config/lib.rs`,
  `hpm-package/manifest.rs`, `hpm-core/storage.rs`, and
  `hpm-core/project.rs` each grew past 1000 lines covering several
  independent concerns. Section types now live in per-section
  submodules; the parent files keep only the top-level type and its
  impl. No public-API change beyond the renames already listed.
- **`#[cfg(test)] mod proptest_helpers;` and `mod cli_validation_tests`
  moved to integration tests** at `crates/hpm-package/tests/properties.rs`
  and `crates/hpm-cli/tests/cli_validation.rs`. The strategies and
  harnesses no longer compile as part of the library.

### Refactor pass (post-0.16.0)

Workspace-wide consolidation pass — structural cleanup, no behavioural
regressions intended. Item-by-item changes:

#### Removed

- **`hpm-python` crate.** Its only consumers were `hpm-core` and
  `hpm-cli`, both internal to this workspace. Folded into
  `hpm-core` as the `hpm_core::python` submodule. External callers
  rewrite `use hpm_python::X` to `use hpm_core::python::X`. The
  workspace goes from five crates to four; `ProjectError::PythonResolution`
  keeps its `Box<dyn Error>` source but the dep-graph rationale for it
  (avoiding anyhow in hpm-core) no longer applies.
- **`.pre-commit-config.yaml`.** Duplicated the `.githooks/pre-commit`
  native hook with a Python tool prerequisite. The native hook is now
  self-contained (no `just` dependency either) and remains the one
  install path: `git config core.hooksPath .githooks`.
- **Unused workspace `tokio-test` and `thiserror`-in-hpm-config deps**
  (`cargo machete`).

#### Renamed

- **`hpm_config::ProjectConfig` → `ProjectPaths`**, file
  `crates/hpm-config/src/project.rs` → `project_paths.rs`. The type
  carries per-project derived paths (`packages_dir`, `lock_file`,
  `manifest_file`), not user-facing config; the new name says so.
  `Config::load_project_config(root)` → `Config::project_paths(root)`
  (no `load_` because it derives paths from a project root, no disk
  read).
- **`hpm_python::dependency` → `hpm_core::python::collection`** and
  **`hpm_core::dependency` → `hpm_core::graph`.** Three crates each had
  a `dependency.rs` module covering different concerns (manifest specs,
  Python collection, runtime graph). Renames eliminate the grep
  collisions; `hpm_package::dependency` (the foundational spec
  module) keeps its name.

#### Changed

- **`LockError` reshape.** The `Read`/`Parse`/`Serialize`/`Write`
  variants — structurally identical to `ConfigError`'s — collapse into
  a single `File(#[from] hpm_package::TomlFileError)` variant. Callers
  matching `LockError::Read { path, source }` etc. must now match
  `LockError::File(TomlFileError::Io(IoOp { path, source, .. }))` or
  similar; the underlying data is unchanged.
- **`hpm_config::ConfigError`** is now a name re-export of
  `hpm_package::TomlFileError`. The four old variants are gone for
  the same reason; same migration path.
- **`RegistryError::IoError(std::io::Error)` and `PackError::Io(io::Error)`**
  now wrap `hpm_package::IoOp` for consistency with the rest of the
  workspace's IO error shape. Display goes from `"I/O error: ..."` to
  `"failed to <verb> <path>"`.
- **`DependencyGraph::nodes()`** returns
  `impl Iterator<Item = &PackageNode>` instead of
  `&HashMap<PackageId, PackageNode>`. Internally backed by
  `petgraph::DiGraph`; cycle detection switched to
  `petgraph::algo::tarjan_scc` and now reports each cycle once as an
  SCC. `add_node` is idempotent on `PackageId`; mutating an existing
  node goes through the new `node_mut(&id)`. `add_dependency` for a
  missing endpoint is a no-op (formerly created a phantom edges entry).
- **`ResolvedDependencySet::add_package`** now canonicalizes the name
  per PEP 503 on insert. Previously two paths could feed `Foo-Bar` and
  `foo_bar` and produce two entries with two distinct content hashes
  (one of them mismatched against the dist-info on disk). The fix
  closes that latent venv-rebuild bug.

#### Added

- **`hpm_package::TomlFileError`** — shared `Read`/`Parse`/`Serialize`/
  `Write` shape for TOML-on-disk files; consumed by `ConfigError` and
  by `LockError`'s `File` variant.
- **`hpm_package::atomic_write(path, content) -> Result<(), IoOp>`** —
  stage-and-rename helper. Four pre-existing crash-safe writes (Config,
  LockFile, Houdini manifest, venv metadata) collapse to one
  implementation site.
- **`hpm_package::user_home()`** — `$HOME`/`%USERPROFILE%` lookup.
  Replaces byte-identical `pub(crate)` helpers that lived in
  hpm-config and (formerly) hpm-python.
- **`hpm_core::python::pep503::normalize`** — exposed PEP 503 name
  canonicalization (used by `add_package` and venv presence checks).
- **`ResolvedDependencySet::from_pip_compile_output(output, py_version)`** —
  named constructor parsing `uv pip compile` stdout. Replaces two
  near-identical parsers in `resolver` and `script_env`.
- **`hpm_cli::error::CliResultExt`** — extension trait with
  `.cli_package(cmd)` / `.cli_network(cmd)` / `.cli_config(cmd)` /
  `.cli_io(cmd)` that lift a `Result<T, E>` into a `CliResult<T>` with
  the standard `Use 'hpm <cmd> --help' …` hint. Fifteen identical
  map_err blocks in the CLI dispatch loop collapse to one method call
  each.

#### Internal

- **All `#[cfg(test)] mod tests { ... }` blocks longer than ~300 lines
  pulled into sibling `<file>_tests.rs` files**, included via
  `#[cfg(test)] #[path = "<file>_tests.rs"] mod tests;`. Source files
  now reflect actual code surface: `manifest.rs` 1850 → 492,
  `storage.rs` 1761 → 766, `project.rs` 1606 → 969, `env_value.rs`
  822 → 521 lines.
- **`time` crate replaces hand-rolled date math.** `lock.rs` had
  ~70 lines of leap-year accounting in `ymd_to_days` / `days_to_ymd` /
  `is_leap_year`. Replaced with `time::Date::from_calendar_date` +
  `OffsetDateTime::now_utc()` and `format_description!`.
- **`.githooks/pre-commit` is now self-contained** (`cargo fmt --check`
  + `cargo clippy` directly), no `just` prerequisite. The
  `pre-commit` recipe in justfile stays as a manual-invocation CLI.

## [0.16.0] - 2026-05-28

Manifest 2.0. Five sections of `hpm.toml` change shape; older manifests
will not parse. The redesign was driven by making the source/built
distinction first-class — the underlying motivation is documented in
the user guide's `[stage]` and "Workflow notes" sections.

### Added
- **`[stage]` section: how the install image is derived from the
  workspace.** Replaces the `[native]`-only filter model with a more
  general placement model. Fields: `output_dir` (default `"dist"`),
  `prepack` (list of `[scripts]` entries run before staging),
  `include` / `exclude` (gitignore-style globs on top of `.gitignore`
  and `.hpmignore`), and `[stage.platform.<plat>].place = [{ from, to }]`
  per-platform placement rules. Each `from` is a workspace-relative
  glob; `to` is either a directory (ends with `/`, basename appended)
  or a literal archive path. Useful for HDK plugins whose `.dylib`
  lives at `build/Release/foo.dylib` in the workspace but should ship
  at `dso/macos-aarch64/foo.dylib`. See `[stage]` in the user guide.

- **`hpm build` command.** Materialises the install image into a
  directory. Runs `[stage].prepack` scripts in sequence, then copies
  workspace files into the output dir using the same rules `hpm pack`
  applies. `--output <dir>` overrides `[stage].output_dir` per
  invocation — users running multiple Houdini sessions in parallel
  point each at its own `--output <tmpdir>`, so rebuilding one
  session's image never fights another session's loaded DSOs on
  Windows. Other flags: `--platform`, `--no-prepack`, `--no-clean`.

- **`[compat].platforms` field.** Declares the platforms this package
  supports. `[stage.platform.<plat>]` entries must reference a platform
  listed here.

- **`install_source` axis on `[runtime]` conditional variants.**
  Filters a branch by install context: `"dev"` matches path-installed
  packages, `"registry"` matches registry/URL installs, absence
  matches both. The axis is hpm-side: branches gated to a non-matching
  install source are filtered out *before* the Houdini package.json is
  generated, so they never appear in the runtime expression.

### Changed
- **`[houdini]` → `[compat].houdini`.** The `min_version` /
  `max_version` pair collapses into a single Cargo-style range string
  (`">=20.5"`, `"^21"`, `">=20.5, <22"`; bare versions alias caret).
  Same grammar `when = { houdini = ... }` already used inside
  conditional `[runtime]` values, so the manifest now speaks one
  Houdini-version vocabulary. Python ABI selection extracts the lower
  bound. CLI: `--houdini-min` / `--houdini-max` collapse into
  `--houdini <range>`.

- **`[env]` + `[dev.env]` → `[runtime]`.** A single table. The
  dev/registry distinction now lives on the `when.install_source` axis
  of each conditional variant. A typical HDK pattern:

      [runtime.HOUDINI_DSO_PATH]
      method = "prepend"
      value = [
        { when = { install_source = "dev" }, set = "$HPM_PACKAGE_ROOT/build/Release" },
        { when = {}, set = "$HPM_PACKAGE_ROOT/dso" },
      ]

- **`[native]` → `[stage]`.** Per-platform filtering moves into
  `[stage.platform.<plat>].place` rules with explicit `from` / `to`
  paths. The platforms list moves to `[compat].platforms`.

- **`[scripts.platform.<os>]` → conditional `cmd` inside the script
  entry.** Per-host script variation uses the same `when`-grammar as
  `[runtime]`, restricted to the `os` axis:

      [scripts.register]
      cmd = [
        { when = { os = "windows" }, set = "tool.exe register" },
        { when = {}, set = "tool register" },
      ]

  Other axes on a script `when` are rejected at manifest validate time
  — HPM has no Houdini-version or Python context at `hpm run` time.

### Removed
- `[houdini]` section. Use `[compat].houdini`.
- `[env]` and `[dev.env]` tables. Use `[runtime]` with `install_source`
  on conditional variants.
- `[native]` section. Use `[compat].platforms` and `[stage]`.
- `[scripts.platform.<os>]` sub-tables. Use conditional `cmd` values
  on individual script entries.
- `HoudiniConfig`, `NativeConfig`, `NativePlatformFiles`, `DevSection`,
  and `PlatformScripts` types are gone from the public API. The
  replacements are `CompatConfig`, `StageConfig`, `PlatformStaging`,
  `StagePlatformRules`, and `PlaceRule`.
- `ScriptEntry::cmd() -> &str`. Conditional entries need a host OS to
  resolve; use `ScriptEntry::resolve_cmd(host_os)` instead.
- `--houdini-min` and `--houdini-max` flags on `hpm init`. Use
  `--houdini <range>`.

### Migration
As of the Unreleased section above, old-format manifests are read
automatically and `hpm migrate` rewrites them to the new shape; this
note stands for the 0.16.0–0.17.1 window, where migration was manual.
Each section's rewrite is mechanical:

| Old | New |
|-----|-----|
| `[houdini]` `min_version = "20.5"` | `[compat]` `houdini = ">=20.5"` |
| `[env]` entry + `[dev.env]` entry on the same key | One `[runtime]` entry whose conditional `value` has one variant per `install_source`. |
| `[native]` `platforms = [...]` + `[native.<plat>]` `files = [...]` | `[compat]` `platforms = [...]` + `[stage.platform.<plat>]` `place = [{ from, to }]`. |
| `[scripts.platform.<os>]` `name = "cmd"` | `[scripts.<name>]` `cmd = [{ when = { os = "<os>" }, set = "cmd" }]`. |

## [0.15.0] - 2026-05-27

### Added
- **`[dev.env]` table in `hpm.toml` for dev-only environment contributions.**
  Mirrors the `[env]` value shape (flat string, conditional `{ when, set }`
  variants, `$HPM_PACKAGE_ROOT` substitution, per-OS / per-Houdini-version
  gating) but only fires when the package is loaded via a path dependency
  (`{ path = "..." }` or `{ path = "...", link = true }`). Motivating case:
  HDK plugin development, where a package's build output lives in its own
  source tree but `HOUDINI_DSO_PATH = "$HPM_PACKAGE_ROOT/build/Release"` is
  a personal-machine path that must not ship in the published archive's
  Houdini manifest. Precedence (highest first): project-level `[env]`
  override, package `[dev.env]` (only when dev-installed), package `[env]`.
  Replacement semantics for shared keys — `[dev.env]` substitutes for the
  matching `[env]` entry rather than emitting both. Inert for any install
  resolved from the registry CAS, so the table stays in the published
  `hpm.toml` without leaking into downstream Houdini manifests.

## [0.14.1] - 2026-05-22

### Changed
- **Per-platform test execution in release pipelines.** The Woodpecker
  `build-{linux,macos,windows}.yml` jobs are now split into three steps —
  `build → test → upload` — so `cargo test --release --workspace` runs on
  each platform before any artifact is uploaded to GitHub Releases. Previously
  only the Linux `check` job ran the test suite, so platform-specific
  regressions (e.g. the Windows junction bug above) could ship in a release
  without ever being exercised. macOS tests run against the x86_64 host slice
  only; aarch64 stays cross-compile-only.

### Fixed
- **Repeated dev-link installs no longer fail on Windows with
  `ERROR_ALREADY_EXISTS` (os error 183).** `remove_dev_link` previously called
  `junction::delete` alone, which strips the reparse point but leaves the
  now-empty directory stub in place — the next `junction::create` at the same
  path then failed because the entry already existed. The Windows branch now
  follows `junction::delete` with `std::fs::remove_dir` so the path is fully
  free for the next link. Manifested as a sync failure on every second-and-
  onward project launch with a `link = true` path dep; the only workaround
  was deleting `~/.hpm/packages/_dev/<slug>@<version>` between launches.

## [0.14.0] - 2026-05-20

### Added
- **Garbage collection for dev (`_dev/`) installs.** `hpm clean` (and
  `hpm clean --comprehensive`) now sweeps stranded entries in
  `~/.hpm/packages/_dev/`. The `_dev/` subtree was previously invisible to
  orphan collection because it's filtered out of `list_installed`, so
  removing a `{ path = "..." }` dep from `hpm.toml` left its snapshot or
  link entry behind forever. A new parallel cleanup pass walks every
  discovered project's path-dependencies, reads each source manifest for
  its `(slug, version)`, and treats anything in `_dev/` outside that union
  as orphan. Link installs are unlinked safely via the existing
  `remove_install_entry` primitive (no `remove_dir_all` traversal into a
  workspace). Projects with an unresolvable path-dep source log a warning
  and don't block cleanup. `ComprehensiveCleanupResult` gains a
  `removed_dev_installs: Vec<String>` field whose entries are prefixed
  `_dev/<slug>@<version>` so CLI output keeps the two cleanup scopes
  distinct.
- **Link-mode installs for path dependencies.** A new opt-in `link = true`
  on `[dependencies] my-dep = { path = "...", link = true }` installs the
  package into `~/.hpm/packages/_dev/<slug>@<version>/` as a symlink (Unix)
  or NTFS junction (Windows) instead of copying. Working-tree edits to
  `.apex` / `.hda` / `.py` / `.shelf` files are picked up by a live Houdini
  session immediately, with no re-sync needed. Junctions (vs NTFS directory
  symlinks) are used on Windows because they don't require Developer Mode
  or admin. Surfaced through `hpm add --path <dir> --link`. The
  legacy snapshot-copy behavior remains the default for path deps so
  existing manifests are unaffected.

### Fixed
- **Symlink-aware target removal in `StorageManager::install_from_path_*`
  and `remove_package`.** Both removal paths now distinguish link entries
  from real directories via `symlink_metadata` (plus `junction::exists` on
  Windows) and remove symlinks/junctions through `remove_file` /
  `junction::delete` rather than `remove_dir_all`. Prevents the catastrophic
  case where a stale Windows junction at a package path would have caused
  `remove_dir_all` to recurse into and delete the user's workspace on the
  next sync or orphan-cleanup. Defensive even without link mode, since a
  junction could have been created out-of-band.

## [0.13.0] - 2026-05-15

### Changed
- **Platform identifiers aligned with the registry API.** `Platform` now
  carries arch-suffixed variants — `linux-x86_64`, `linux-aarch64`,
  `macos-x86_64`, `macos-aarch64`, `windows-x86_64`, `windows-aarch64` — plus
  an OS-agnostic `universal`, matching the registry's `build.platform` enum
  verbatim. `hpm pack --platform` and the `[native].platforms` list in
  `hpm.toml` accept any of these. `Platform::current()` reports the
  arch-suffixed variant for the host, so auto-detect on Apple Silicon now
  returns `macos-aarch64` instead of the old fat-binary identifier.

### Removed
- **`macos-universal` platform identifier.** The legacy hpm-only "fat binary"
  tag was dropped — the API rejects it, and the new `macos-x86_64` /
  `macos-aarch64` (or `universal` for OS-agnostic content) cover both
  meanings explicitly. Existing `hpm.toml` manifests carrying
  `macos-universal` in `[native].platforms` or any `[native.macos-universal]`
  section fail to parse and must be migrated to the arch-suffixed names.
  `Platform::os_key()` now returns `Option<&'static str>` (`None` for
  `Universal`).

## [0.12.3] - 2026-05-14

### Added
- **`prepare_script_env` and `ScriptEnvHandle` in `hpm-python`.** Promotes
  per-script venv preparation from a private helper inside `hpm run` to a
  shared, spawn-strategy-agnostic API. Given a `ScriptEntry`, the function
  lazily bootstraps bundled uv, materializes the venv if needed, and
  returns a `ScriptEnvHandle` that carries the env-var mutations
  (`VIRTUAL_ENV`, prepended `PATH`) the caller must apply before spawning.
  `apply_to(&mut HashMap<String,String>)` folds those mutations into a
  caller-staged env map, so outside embedders — `hpm run` (shells via
  `cmd /C` / `sh -c`) and an embedder's hook runner
  (direct-spawn via `CreateProcessW` / `execvp`) — consume the same handle
  through their own spawn primitives. Plain string entries and table-form
  entries with neither `python` nor `requirements` get a default no-op
  handle. `ensure_script_venv` + `venv_bin_dir` remain exported as
  lower-level escape hatches.

### Changed
- **`hpm-cli` `run.rs`** routes its env-prep through `prepare_script_env`
  instead of its own `ensure_script_venv_for` / `prepend_path` helpers,
  so a manifest-handling change in `hpm-python` is picked up by every
  embedder without per-caller drift.

## [0.12.2] - 2026-05-13

### Added
- **`ProjectManager::new_with_auth`.** Closes the parallel gap to the
  0.12.1 `RegistrySet::from_configs_with_auth` work: `ProjectManager`
  builds its own `RegistrySet` internally inside `sync_dependencies` and
  `resolve_and_install_from_registry`, and those previously went through
  the no-auth constructors regardless of how the embedder built its own
  registry sets. For visibility-gated registries (an API registry that shows
  private packages only to signed-in callers), that meant a desktop pre-flight could resolve a
  PRIVATE dep correctly via an authenticated set, then `hpm install`'s
  Simple/Registry → registry-lookup branch would fire its own anonymous
  `get_version` for the same dep and 404. The new constructor stashes an
  `Option<String>` on the manager; both internal sites now build their
  `RegistrySet` via `from_configs_with_auth(..., self.auth_token.as_deref())`.
  `ProjectManager::new` becomes a one-line delegate with `None`, so
  existing callers (`hpm-cli`, every other embedder) keep working as
  anonymous. Token semantics mirror the registry variant: callers
  tracking a refreshing token rebuild the `ProjectManager` per
  operation. Static-token API on `RegistrySet` and on `ProjectManager`
  is now a matched pair.

## [0.12.1] - 2026-05-13

### Added
- **`ApiRegistry::with_auth_token` and `RegistrySet::from_configs_with_auth`.**
  Embedded callers can now build a registry set
  that attaches `Authorization: Bearer <token>` to every API-registry
  request. Required for visibility-gated registries: server-side, such
  a registry shows anonymous callers only PUBLIC
  packages, so an org member trying to install their own org's PRIVATE
  package previously got a 404 from `get_versions` and the package was
  silently dropped from the generated `hpm.toml`. The token header is
  marked sensitive (reqwest won't log it). Git registries ignore the
  token — there is no auth story for the git index yet. Both
  `ApiRegistry::new` and `RegistrySet::from_configs` are unchanged
  (delegate to the new entry points with `None`), so existing callers
  including the CLI keep working as anonymous.

## [0.12.0] - 2026-05-13

### Added
- **`hpm update` actually does something now.** The previous implementation
  was a placebo — `find_available_updates` synthesised version numbers
  (`format!("{}.1", current_version)`), `query_pypi_latest` returned a
  hardcoded string. Real impl: parse each registry dep's spec as
  `semver::VersionReq`, query the registry for all versions, pick the
  highest non-yanked match, compare against `hpm.lock`. Dry-run prints the
  diff (human, JSON, JSON-lines, JSON-compact). Apply rewrites the
  manifest spec to the resolved exact version and re-runs install. Honours
  `--packages` filtering, warns when a locked version has been yanked,
  prompts before applying unless `--yes`.
- **`InstallOutcome` is now part of the public `hpm-core` API.** Returned
  per-dep from `ProjectManager::sync_dependencies`, carries the install
  path plus the lockfile-relevant `checksum` / `source` (both `Option`
  because CAS short-circuits don't refetch). Library consumers that want
  to drive their own lockfile build can do so from these outcomes.
- **`RegistrySet::from_config(&Config)`** convenience constructor. Was
  previously a free function inside the CLI's `registry` command module.

### Changed
- **`ProjectManager::new` now takes an `Arc<Config>` parameter** (breaking
  change for library consumers). The
  constructor used to call `Config::load()` internally, and so did
  `resolve_and_install_from_registry` / `sync_dependencies` — so a single
  embedded "install package" operation triggered three disk reads of
  `~/.hpm/config.toml` per click, each with a `[hpm_config] Loaded user
  configuration from …` log line drowning out unrelated warnings.
  Callers now load `Config` once and share it via `Arc<Config>`; internal
  methods read from `self.config`. `hpm-cli` was updated in lockstep:
  each command loads `Config` exactly once via `load_cli_config()` and
  passes `&Config` down, eliminating the redundant second load inside
  `install` and the third load `hpm add` → `install` used to trigger.
  `Config` is now re-exported from `hpm-core`.
- **`Config::load` success path is now `debug!`, not `info!`.** Embedded
  callers that legitimately load config once per operation no longer get
  a `[hpm_config] Loaded user configuration from …` line per call. The
  malformed-config `warn!` is unchanged.
- **`ProjectManager::sync_dependencies` returns `Vec<(String,
  InstallOutcome)>`** instead of `()`. Two reasons: (1) callers (the CLI,
  the desktop client) can now build a lockfile from sync's output; (2)
  the same call site now does parallel installs internally via a
  `JoinSet` — the parallel install path was previously duplicated in
  `hpm-cli::commands::install`.
- **`hpm install` is now a thin shell over `ProjectManager`.** The
  command goes from 1118 lines to ~315: it loads + verifies the existing
  lockfile, constructs a `ProjectManager`, calls `sync_dependencies`,
  builds a fresh lockfile from the returned outcomes (backfilling
  short-circuited entries from the prior lockfile), and writes it.
  `--frozen-lockfile` semantics tightened: previously the flag just
  skipped lockfile regeneration; now `install` aborts when the
  freshly-resolved set differs from the prior lockfile.
- **`ProjectError` variants carry typed source chains.** The stringly-typed
  `DirectoryCreation(String)`, `DirectoryRead(String)`,
  `PackageInstallation(String)`, `StorageRead(String)`,
  `InvalidDependency(String)`, `PythonResolution(String)` were replaced
  with `#[from]` / `#[source]` variants: `DirectoryCreation { path,
  source: io::Error }`, `Storage(Box<StorageError>)`,
  `Fetch(Box<FetchError>)`, `InvalidPackageSource(PackageSourceError)`,
  `NoRegistriesConfigured { name, version_req }`, `RegistryResolution {
  name, version_req, source: Box<RegistryError> }`, `NoMatchingVersion {
  name, version_req }`, `PythonResolution(Box<dyn Error + Send + Sync>)`.
  Downstream `match` arms that read the old `String` payload need
  rewriting against the typed variants.
- **`hpm-cli::commands::clean` collapsed 6× duplicated control flow.**
  The dry-run / automated / interactive × packages / python /
  comprehensive matrix is now a `(Scope, Mode)` parametrisation; 401
  lines down to 240, six functions down to three.
- **`hpm init --vcs=git` propagates `git init` failures** instead of
  warning and reporting success. If the user asked for a VCS and git is
  missing or fails, the whole init fails.
- **Top-level `Cargo.toml` is now a pure workspace manifest.** Was a
  hybrid `[package]` + `[workspace]` with a stub `src/lib.rs` "documentation-
  only crate" — removed.

### Removed
- **`hpm-resolver` crate (~2,330 lines).** Claimed to be PubGrub but
  skipped conflict-driven clause learning ("`Simplified conflict
  resolution`"); zero external callers. The install path picks the
  highest matching version per package, which doesn't need a constraint
  solver. Re-add when transitive resolution becomes a real requirement.
- **`hpm publish` subcommand.** The body was a help blurb pointing users
  at the registry publishing workflow that lives elsewhere (with the
  registry). A command that pretends to be documentation
  is worse than no command.
- **`hpm clean --package <name>` flag.** Declared, parsed by clap, and
  tested, but `execute_clean` never read it — pure CLI fiction.
- **Fake disk-space estimates.** `"Estimated disk space freed: ~NMB"`
  was `removed.len() * 10MB` regardless of actual content.
  `ComprehensiveCleanupResult::format_total_space_*` is gone.
- **`Registry::config()` trait method + `RegistrySet::refresh_all()`.**
  Both had zero callers anywhere. The `RegistryConfig` type backing
  `config()` is also gone.
- **`.hpmref` / symlink legacy sweep.** `install.rs` used to clean up an
  earlier install layout that doesn't exist anymore.
- **`ProjectError::ConfigLoad`** and `ProjectError::PackageNotFound`
  variants. Both unused after the typed-error refactor.

### Fixed
- **Stub `hpm update` no longer lies.** Even before the real implementation
  landed, the placebo body was replaced with a `bail!` pointing users at
  the manual workaround.

## [0.11.3] - 2026-05-11

### Fixed
- **API registry no longer installs the wrong-platform archive when the
  registry returns non-canonical platform names.** `ApiRegistry::get_version`
  previously compared `builds[].platform` against the canonical long form
  (`"windows-x86_64"` / `"linux-x86_64"` / `"macos-universal"`) with strict
  string equality, then fell through to `builds.first()` when no entry
  matched. A registry that emitted the short OS form (e.g. `"WINDOWS"`,
  `"LINUX"`) would silently get an arbitrary archive — on Windows hosts
  installing multi-platform packages, the Linux `.so` build could be
  unpacked instead of the Windows `.dll` build, with no error surfaced
  until Houdini failed to load the plugins.

  The selector now (1) accepts both the canonical long form and the short
  OS form (`"windows"`/`"linux"`/`"macos"`, case-insensitive), (2) treats
  a missing `platform` field or `"universal"` (case-insensitive) as a
  universal fallback, and (3) returns a new `RegistryError::NoCompatibleBuild`
  error when every build is platform-tagged and none match the host —
  instead of silently picking the first one. Issue #3.

## [0.11.2] - 2026-05-11

Tagged but not released — the `check` workflow failed clippy on Rust 1.95
(`needless_lifetimes` lint) before any platform binaries were built. The
fix and the platform-selection change ship together in v0.11.3.

## [0.11.1] - 2026-05-08

### Fixed
- **`hpm pack` on Windows now writes ZIP entry names with `/` separators**,
  as required by the ZIP spec (APPNOTE 4.4.17.1). Previously the entry
  name went through `Path::to_string_lossy()`, which uses the OS
  separator — so packs produced on Windows contained entries like
  `config\.gitkeep`. Most consumers tolerated this, but strict ones
  (e.g. SideFX hpackage upload) rejected the archive outright. Packs
  produced on Linux/macOS were already correct.
- **`hpm pack` on Windows now correctly excludes other-platform files
  from `[native]` packages.** The platform filter compared manifest
  globs (e.g. `lib/windows-x86_64/*`) against `Path::to_string_lossy()`,
  which on Windows produced backslash-separated strings the globs could
  not match — so platform-specific archives ended up bundling files
  from every platform. Packs produced on Linux/macOS were already
  correct.
- **Cached directory checksum is now host-OS-independent.** The
  per-package digest used by `ArchiveFetcher`'s on-disk checksum cache
  hashed `Path::to_string_lossy()` of each relative entry, producing
  different digests on Windows vs. Unix for the same tree. Now
  normalized to `/`. Existing Windows caches are recomputed once on
  first access; Unix caches are unaffected.

## [0.11.0] - 2026-05-06

### Added
- **`hpm run <script> [args...]` executes `[scripts]` entries.** Sets
  `HPM_PACKAGE_ROOT` to the manifest directory, honours
  `[scripts.platform.<os>]` overrides, and forwards trailing arguments
  to the script. Replaces the previous placeholder that printed
  "not yet implemented".
- **Per-script Python venvs.** `[scripts]` entries can opt into a
  uv-managed virtual environment by switching to the table form with
  `cmd`, optional `python`, and optional `requirements`:

  ```toml
  [scripts.setup]
  cmd          = "python scripts/setup.py"
  python       = "3.11"
  requirements = ["PySide6>=6.6"]
  ```

  `hpm run` resolves `requirements` through the same uv pipeline that
  backs `[python_dependencies]`, materializes a content-addressable
  venv at `~/.hpm/venvs/<hash>/`, and prepends its `bin/` (or
  `Scripts/` on Windows) to `PATH` so `python` in the command resolves
  to the pinned interpreter. Two scripts whose `python` +
  `requirements` resolve to the same closure share one venv. Plain
  string entries keep their prior behaviour. Resolves [#2].

### Changed
- **`PackageScripts.commands` and `PlatformScripts.{linux,macos,windows}`
  are now `IndexMap<String, ScriptEntry>` (was `IndexMap<String, String>`).**
  `ScriptEntry` is an untagged enum: a bare string keeps the shorthand
  form, the table form carries the new `python` / `requirements`
  hints. `PackageManifest::resolved_scripts` and `script_for` return
  `ScriptEntry` values; use `.cmd()` to get the command string. Plain
  manifests are wire-compatible.

## [0.10.2] - 2026-05-05

### Fixed
- **Project Houdini version now drives Python venv ABI.** Previously HPM
  derived the target Python from each dependency package's
  `[houdini].min_version`, so a project pinned to Houdini 22 (Python 3.13)
  consuming a `min_version = "21.0"` package would silently get a 3.11
  venv — wheels resolved against 3.11 then crashed on import inside
  Houdini 22's interpreter. The project's own root-manifest
  `[houdini].min_version` is now authoritative; per-package values
  describe compatibility floors only. Two or more dependency packages
  declaring conflicting `min_version` values (e.g. 21 + 22) used to fail
  resolution outright; with a project context they now resolve cleanly
  against the project's Houdini.
- **Python resolution no longer hard-fails on machines without any
  Python installed.** `uv pip compile` requires an interpreter, and on a
  clean Windows install (no system Python, no managed CPython yet) it
  errored with `No interpreter found in virtual environments, managed
  installations, search path, or registry`. HPM now invokes
  `uv python install <version>` ahead of resolution and venv creation,
  pins `UV_PYTHON_DOWNLOADS=automatic`, and routes managed CPython
  installs into `~/.hpm/uv-python/` to keep them inside HPM's tree.

### Changed
- **`hpm_python::collect_python_dependencies` signature now takes
  `project_houdini_version: Option<&str>` as its first argument.** Pass
  the project's `[houdini].min_version` to override per-package mapping
  (recommended); pass `None` to keep the legacy per-package behaviour.

## [0.10.1] - 2026-05-05

### Added
- **`hpm-core::packer` exposes byte-based checksum and signing helpers.**
  `compute_bytes_checksum(&[u8]) -> String` and
  `sign_bytes(&[u8], &SigningKey) -> (String, String)` join the existing
  path-based `compute_archive_checksum` / `sign_archive` (which now call
  through to the byte versions). `SigningKey` is re-exported from
  `hpm_core::packer` so downstream callers don't need a direct
  `ed25519-dalek` dependency. Lets tooling that mutates archive bytes
  after pack — e.g. a SideFX upload flow, which
  reshapes the flat `hpm pack` archive into hpackage's expected
  `{slug}.json`-at-root + content-under-`{slug}/` layout — recompute
  the SHA-256 and re-sign without round-tripping through disk.

## [0.10.0] - 2026-05-04

### Added
- **`[env]` values can now be conditional on Houdini version, OS, or
  Python.** A `value` may be either a flat string (today's case, unchanged)
  or an ordered list of `{ when, set }` variants. hpm lowers each branch
  into the expression-object array form that Houdini's `package.json`
  documents, so a single archive can ship per-major resolver builds —
  e.g. `resolver/houdini21/`, `resolver/houdini22/` — and Houdini picks
  the matching one at startup. `when` accepts `houdini` (Cargo-style req:
  `^21`, `~21.5`, `>=21,<22`, bare-major shorthand), `os` (`linux`/
  `macos`/`windows`), and `python` (`3.11`, etc.); axes combine with
  `and` and unknown keys are rejected. `$HPM_PACKAGE_ROOT` is
  substituted in each branch; any other `$VAR` passes through verbatim
  for Houdini's own expansion. Malformed selectors fail at manifest
  validation time. New types in `hpm-package`: `EnvValueSpec`,
  `EnvValueVariant`, `WhenSelector`, plus `ManifestEnvEntry::lower` as
  the single substitution-and-emit path.

### Changed
- **`hpm install` now writes to the same canonical CAS as
  `hpm sync`/`ProjectManager::sync_dependencies`.** Previously the two
  commands maintained parallel storage layouts in `~/.hpm/packages/`
  — `<safe_name>-<version>/` (install) vs `<slug>@<version>/` (sync) —
  and several latent bugs lived in the divergence. After this change:
  - `ArchiveFetcher` extracts into a staging dir at `~/.hpm/fetch/`,
    not the CAS.
  - URL/registry deps copy into `~/.hpm/packages/<slug>@<version>/` via
    `StorageManager::install_from_path`.
  - Path deps bypass the fetcher and go straight to
    `~/.hpm/packages/_dev/<slug>@<version>/` via `install_from_path_dev`,
    matching `sync_dependencies`' isolation guarantees.
  - The per-project `<.hpm>/packages/<name>` symlinks (Unix) and
    `<name>.hpmref` reference files (Windows fallback) are gone —
    Houdini JSON manifests already carry absolute CAS paths. The sweep
    introduced earlier still cleans up these legacy entries on upgrade.
- **Breaking (library API):** new `hpm_core::cas_install_dir(packages_dir,
  name, version)` returns the canonical install path
  (`<packages_dir>/<slug>@<version>`) for a lockfile dependency name.
  `LockFile::verify_checksums` now uses it; the existing
  `fetcher_install_dir` helper documents itself as the staging path.
- **Breaking (library API):** `PackageSource` is no longer an enum
  with `Url` and `Path` variants — it's a URL-only struct
  `{ url, version }` consumed exclusively by `ArchiveFetcher`. Path
  dependencies bypass the fetcher entirely now and don't need a
  `PackageSource`. The previous `PackageSource::path`,
  `PackageSource::is_url`/`is_path`/`local_path`, the `cache_key()`
  helper, and `seahash_simple` are gone. `FetchError::PathNotFound`
  is removed (no longer constructible) and `ArchiveFetcher::fetch`
  no longer takes a path branch.
  - The lockfile retains both shapes via a new
    `hpm_core::LockedSource` enum (`Url { url, version }` /
    `Path { path }`), used by `LockedDependency.source`. Same TOML
    wire format (`type = "url"` / `type = "path"`) — existing
    lockfiles continue to deserialise.

### Added
- `hpm_package::PackagePath` — validated newtype for the canonical
  `creator/slug` package identifier. Validates kebab-case at
  deserialization, so `creator()` and `slug()` return `&str` (no
  `Option`) and downstream consumers can stop defending against
  malformed paths.

### Changed
- **Breaking (library API):** `PackageInfo.path` is now
  `PackagePath` instead of `String`. `PackageManifest::new` takes
  `PackagePath`; callers can use
  `PackagePath::new("creator/slug").unwrap()` for static identifiers
  in tests, or propagate the parse error in production code.
  `PackageInfo::creator()` and `slug()` no longer return `Option`.
  The `is_valid_package_path` and `is_valid_slug` helpers on
  `PackageManifest` are gone — validation lives on `PackagePath`.
- **Breaking:** `InstalledPackage` drops three fields:
  - `name: String` (the bare-slug shadow of `manifest.package.path`).
    Use `installed.slug()` or `installed.manifest.package.slug()`.
  - `installed_at: SystemTime`. Field was set on every construction
    and read nowhere; the `metadata.created().unwrap_or_else(now)`
    fallback that masked filesystem-level errors is also gone.
  - With `name` and `installed_at` removed, the struct is now just
    `{ version, manifest, install_path }`.
- **Breaking:** `PackageSpec` drops `registry: Option<String>` and
  `PackageSpec::with_registry`. Both were only set/read in tests.
- **Breaking:** `VersionReq::new` returns `Err` for any input
  `semver::VersionReq::parse` rejects (instead of silently storing
  `parsed: None` and falling back to literal string equality in
  `matches`). `VersionReq::parse` (the alias for `new`) is removed.
- **Breaking:** Five string-typed `ProjectError` variants
  (`ManifestRead`, `ManifestParse`, `ManifestWrite`, `ManifestRemoval`,
  `JsonSerialization`) replaced with typed siblings:
  `ManifestIo { op, path, source }`, `ManifestEdit { path, source }`,
  `ManifestStructure { path, message }`, and
  `HoudiniManifestSerialize { path, source }`. The "no hpm.toml"
  pre-edit case in `update_project_manifest` now reuses
  `ManifestLoadError::NotFound`.
- `ProjectManager.fetcher` is no longer `Option<ArchiveFetcher>`.
  The "No fetcher available" arm of `ProjectError::PackageInstallation`
  is gone (it was unreachable — `fetcher` was set to `Some(...)` at
  construction).
- CLI commands `hpm search`, `hpm clean`, and `hpm update` no longer
  silently fall back to `Config::default()` when `Config::load`
  fails. `Config::load` already handles malformed user-config
  internally; these wrappers were swallowing project-config parse
  errors.

### Fixed
- `hpm update` now uses `PackageManifest::from_path` (one of the four
  spots collapsed in this release) instead of its own
  `read_to_string` + `toml::from_str` boilerplate.
- `PackageManifest::is_valid_semver` now delegates to
  `semver::Version::parse`. The prior hand-rolled split-on-`.` +
  parse-as-`u32` check rejected valid pre-release identifiers like
  `1.0.0-alpha.1` and build metadata like `1.0.0+build.5`, so
  `manifest.validate()` would fail on perfectly legitimate package
  versions. The version field on `PackageInfo` is still a `String`
  on the wire (matching what's in `hpm.toml`); this only changes
  what `validate()` accepts.
- `ProjectManager::sync_dependencies` now sweeps stale per-package Houdini
  manifests in `<project>/.hpm/packages/`. Previously, a `<slug>.json`
  written by a prior sync was left on disk after its slug dropped out of
  the dependency set (path-dep override removed, registry yank, manual
  edit), and Houdini kept loading the orphaned package on launch. Non-
  `.json` entries in the directory are not touched.
- `StorageManager::install_from_path_dev` now isolates path-installed
  ("dev") packages under `~/.hpm/packages/_dev/<slug>@<version>/` instead
  of clobbering the shared registry CAS at the same `(slug, version)`.
  `list_installed` skips the `_dev` subtree, so an `ensure_installed`
  cache lookup from another project resolving the coordinate from a
  registry can no longer be silently served the dev content. The Path
  arm of `sync_dependencies` is the only caller; registry/URL installs
  continue to use `install_from_path`.
- `hpm install` now sweeps stale entries in `<project>/.hpm/packages/`
  after writing manifests. The CLI command duplicates much of
  `sync_dependencies` and was missing the same sweep — a `<name>.json`,
  symlink, or `.hpmref` left over from a previous install kept loading
  the orphan dep on Houdini launch. Files with unrecognised extensions
  (e.g. user-authored README.md) are left alone.
- Four call sites now use `PackageManifest::from_path` instead of
  hand-rolled `read_to_string` + `toml::from_str`:
  `discovery.rs::check_project_path`,
  `manifest_utils.rs::load_manifest`,
  `install.rs::load_package_manifest`, and `pack.rs`. They get the
  same path-attached `ManifestLoadError` already used by
  `ProjectError`/`StorageError`, and `discovery.rs` drops its
  parallel `DiscoveryError::ManifestRead/ManifestParse(PathBuf, String)`
  variants in favour of `Manifest(ManifestLoadError)`.
- `LockFile::verify_checksums` now actually verifies. The previous
  implementation looked for `<packages_dir>/<name>@<version>` while
  `ArchiveFetcher` extracts to `<packages_dir>/<safe_name>-<version>`
  (where `safe_name` replaces `/` with `-`), so the inner branch
  never ran and every install / `hpm audit` reported "Package
  checksums verified" without comparing a single byte. The path
  computation now flows through a shared `fetcher_install_dir`
  helper, and a missing package surfaces as the new
  `LockError::PackageMissing` variant rather than a silent skip.

## [0.9.5] - 2026-05-01

### Added
- `hpm_core::fetch_manifest(name, version, registry_set, storage)` — fetch a
  parsed `PackageManifest` by `(name, version)` without project context. Reads
  from CAS when the package is already installed; otherwise resolves via
  `RegistrySet`, downloads via `ArchiveFetcher`, and installs into CAS as a
  side effect. Pass `""` or `"latest"` as the version to resolve the highest
  semver across configured registries. The companion `FetchManifestError`
  wraps `StorageError`/`RegistryError`/`FetchError` and is re-exported from
  `hpm-core`. Intended for tools that need to inspect a package's `[env]`,
  `[scripts]`, or `[houdini]` sections before the user installs it into a
  project.
- `hpm_package::PackageManifest::from_path(path)` constructor and a
  `ManifestLoadError` enum with `NotFound`/`Read`/`Parse` variants. Each
  variant carries the offending `PathBuf`, so a corrupted or missing
  manifest is now reported with its source path instead of a bare TOML
  diagnostic. Replaces four duplicated `read_to_string` + `toml::from_str`
  sites in `hpm-core`.

### Changed
- **Breaking (library API):** `StorageError::ManifestRead(String)` and
  `StorageError::ManifestParse(toml::de::Error)` are replaced by a single
  `StorageError::Manifest(ManifestLoadError)` variant. Same change for
  `FetchManifestError`. Match arms on the old variants need to migrate to
  `Manifest(ManifestLoadError::{NotFound, Read, Parse} { path, .. })`.
  `ProjectError` keeps its existing `ManifestRead`/`ManifestParse` string
  variants (still used by the `toml_edit`-based edit paths in
  `update_project_manifest` and `remove_from_project_manifest`) and adds
  a `Manifest(ManifestLoadError)` variant for the typed-parse path.

### Fixed
- `test_deprecated_commands` in `hpm-cli` no longer inherits the
  developer's `$HOME` and read the real `~/.hpm/config.toml`. The test
  now overrides `HOME`/`USERPROFILE` to a `TempDir` via a new
  `hpm_binary_isolated()` helper, so it passes regardless of whether the
  developer has registries configured locally.

## [0.9.4] - 2026-04-30

### Fixed
- Project sync no longer redundantly re-fetches and re-installs every
  registry dependency. The `ensure_installed` short-circuit compared the
  scoped dependency name from `hpm.toml` (e.g. `creator/slug`) against
  `InstalledPackage.name`, which only carries the bare slug, so the lookup
  never matched and every sync fell through to remove-and-recopy the CAS
  entry. Both `ensure_installed` and `ensure_installed_from_url` now route
  through `matches_spec_name`, which bridges scoped and bare forms. On
  Windows this also prevents `os error 5` aborts when a running Houdini
  process held open handles into a package directory that another project
  was about to redundantly reinstall.
- `StorageManager::install_from_path` now maps `PermissionDenied` from the
  pre-install removal step into a dedicated `StorageError::PackageInUse`
  variant with an actionable message ("close any running Houdini that
  depends on it and try again") instead of leaking a raw `os error 5`.

## [0.9.3] - 2026-04-29

### Added
- `RegistryEntry.created_at: Option<String>` (ISO 8601). Populated by API registries that emit it; git registries deserialize to `None`. Lets clients surface per-version publish timestamps.

### Removed
- `RegistryEntry.license`. The field was unused by hpm-core and never populated by any registry implementation.

## [0.9.2] - 2026-04-29

### Fixed
- `ArchiveFetcher` now extracts both ZIP and gzipped tar archives, dispatching
  on the file's leading magic bytes (`50 4B 03 04` → ZIP, `1F 8B` → tar.gz)
  rather than assuming ZIP. Previously every fetched archive was unconditionally
  read as ZIP, so a registry entry whose URL pointed at a `.tar.gz` (e.g.
  produced by `tar -czf` in package CI) failed extraction with a misleading
  "Could not find EOCD" error and blocked the entire project install. The
  download cache key no longer carries a `.zip` extension since format is
  determined by content. Path-traversal validation runs in both extractors.

## [0.9.1] - 2026-04-28

### Fixed
- `hpm pack --platform <X>` no longer drops files that are listed under
  multiple platforms in `[native.<plat>].files`. The per-platform filter
  previously assembled an exclude set from every other platform's globs
  without consulting the target's own globs, so a glob listed identically
  under all platforms (e.g. a shared install path used by every binary
  flavour) was excluded from every archive. The filter now treats the
  target's globs as an inclusion override: a path matched by both the
  target and another platform is kept in the target's archive. Distinct
  per-platform globs continue to behave as before.

## [0.9.0] - 2026-04-27

### Added
- `[env]` entries in `hpm.toml` accept `required = true`. A package can
  declare an env var without a `value` to mark it as a placeholder that
  the consuming project's `[env]` must override; `hpm install` and
  project sync error out with `MissingRequiredEnv` when no value is
  supplied (by either the package's default or the project override),
  so packages aren't silently launched without env vars they depend on.

### Changed
- `ManifestEnvEntry::value` is now `Option<String>` (was `String`) to
  support required-without-default placeholders. TOML manifests are
  backward compatible — existing `value = "..."` entries still parse —
  but Rust API consumers that read the field directly need to update.

## [0.8.2] - 2026-04-23

### Fixed
- `VenvManager::ensure_virtual_environment` now treats a venv whose
  `metadata.json` fails to deserialize as stale and rebuilds it, instead
  of propagating the parse error as a hard launch failure. This
  self-heals venvs written by pre-0.8 hpm (ISO 8601 timestamp strings)
  when launched by 0.8+ (i64 epoch seconds), without users needing to
  manually delete `~/.hpm/venvs/<hash>/`.
- `Config::load` no longer aborts when `~/.hpm/config.toml` is
  malformed. It warns and falls back to defaults, so a corrupted user
  config can be repaired with any `hpm` command instead of requiring a
  manual file edit. Project `.hpm/config.toml` still fails hard.
- `hpm install --frozen-lockfile` now fails loudly when `hpm.lock`
  exists but can't be parsed, instead of silently skipping checksum
  verification and defeating the reproducibility guarantee the flag
  promises.
- `Config::save`, `LockFile::save`, the per-package Houdini manifest
  writer, and venv `metadata.json` updates now stage writes to
  `<path>.tmp` and atomically rename into place, so a crash mid-write
  can't leave a truncated `config.toml`, `hpm.lock`,
  `.hpm/packages/*.json`, or `~/.hpm/venvs/<hash>/metadata.json`. The
  venv self-heal still covers any legacy truncation that slipped in
  before this change.

## [0.8.1] - 2026-04-23

### Fixed
- `ProjectManager::add_dependency` now resolves first-install packages
  through the configured registries (mirroring `sync_dependencies`)
  instead of calling a stub that always returned `PackageNotFound`.
  Scoped names like `creator/slug` are also matched correctly against
  already-installed packages.

### Removed
- `StorageManager::install_package` (the unimplemented stub). Callers
  should go through `ProjectManager::add_dependency` or
  `StorageManager::install_from_path`.

## [0.8.0] - 2026-04-22

### Breaking Changes
- Dropped support for Houdini 19.x (Python 3.7) and Houdini 20.0–20.4
  (Python 3.9). Both Python interpreters are past upstream end-of-life.
  `hpm install` now errors out on these versions instead of creating a
  venv against a dead ABI. The new minimum is Houdini 20.5.
- Default `[houdini].min_version` generated by `hpm init` is now `"20.5"`
  (was `"19.5"`). Same for the fallback templates in `hpm-package`.
- Removed the `hpm-error` workspace crate. Its `HpmError` type was never
  produced by any code path. Domain errors now live in their producing
  crate (`StorageError`, `ResolverError`, `ConfigError`, ...) and surface
  through `hpm_cli::error::CliError`.
- Removed the `hpm_python::update` module and its `PythonUpdateManager`
  facade. `hpm update` now calls `VenvManager::ensure_virtual_environment`
  directly after resolving dependencies. The stub methods
  (`check_python_updates`, `query_latest_python_version`,
  `link_package_to_venv`, `is_venv_used_by_other_packages`) always
  returned `Ok(false)`/`Ok(())` and are gone.
- Removed the system-`uv` fallback in `hpm_python::bundled`. HPM now
  always uses its bundled `uv`; if the bundled binary cannot be
  downloaded, `hpm` errors out instead of silently running against a
  system `uv` that may not match the expected cache layout.
- Removed `unsafe { env::set_var }` global mutation in `hpm_python::bundled`.
  UV environment variables are now applied per-command via
  `std::process::Command::env`.
- `VenvMetadata.created_at` / `last_used` and `OrphanedVenv.created_at` /
  `last_used` now serialise as Unix-epoch seconds (i64) instead of
  chrono's RFC 3339 string. Existing venv metadata files will fail to
  parse and should be removed; HPM will rebuild them on next use.
- `StorageManager::cleanup_comprehensive` now takes a `dry_run: bool`
  argument and replaces the old `cleanup_comprehensive_dry_run` method.
- Removed the unused `PythonError`, `PythonResult`, `RegistryProvider`
  and `RegistryClient` types. Custom `PackageProvider` impls no longer
  need `#[async_trait]` — the trait now uses native async-fn-in-trait.

### Added
- Support for Houdini 22.x → Python 3.13.
- `[scripts.platform.<os>]` sub-tables (`linux`/`macos`/`windows`) for
  per-OS overrides of package scripts. Top-level `[scripts]` entries
  still apply on every platform; platform-specific entries win for the
  matching host. New helpers `PackageManifest::resolved_scripts` and
  `script_for` expose a single resolution rule for desktop / CLI / CI
  consumers.

### Changed
- `map_houdini_to_python_version` error message now lists the new
  supported range (20.5+, 21, 22) and explicitly names 19.x and 20.0–20.4
  as EOL-dropped.
- `Config::load()` errors are now propagated in `ProjectManager::new`,
  `ProjectManager::sync_dependencies`, and several CLI subcommands
  (`add`, `install`, `registry …`, `search`). Previously malformed
  `config.toml` files were silently swallowed and replaced with defaults.
- `Config` deserialisation now relies on `#[serde(default)]` on every
  field instead of the `PartialConfig` → `into_config()` machinery,
  cutting ~120 lines of boilerplate.

### Security
- Picked up `rustls-webpki` 0.103.12+ (via `cargo update`) which fixes
  RUSTSEC-2026-0098 and RUSTSEC-2026-0099 (name-constraint bypass).

### Removed (dependency cleanup)
- Dropped the following direct/indirect dependencies: `miette`,
  `owo-colors`, `anstream`, `futures`, `dirs`, `home`, `which`, `chrono`,
  `async-trait` (from `hpm-resolver`; retained in `hpm-core` where
  `Box<dyn Registry>` still needs it).
- Transitive crate count went from 377 to 345.

## [0.7.2] - 2026-04-19

### Fixed
- `VenvManager::ensure_virtual_environment` now self-heals venvs left
  half-installed by earlier hpm versions. Previously, if a pre-0.7.1 run had
  created a venv directory whose `metadata.json` claimed the packages were
  installed but whose `site-packages/` was empty (the `--target` bug),
  upgrading to 0.7.1 wasn't enough — `ensure_virtual_environment` trusted
  the existing directory and skipped the install. It now checks that each
  resolved package has a `dist-info` in `site-packages/` before reusing the
  venv, and deletes + rebuilds when the check fails.

## [0.7.1] - 2026-04-19

### Fixed
- `hpm install` now actually installs Python dependencies into the shared
  venv. The installer had been running `uv pip install --target
  {venv}/lib/python/site-packages` — a path no real venv uses — so uv planted
  files where the venv's own interpreter never looked, leaving
  `~/.hpm/venvs/<hash>/Lib/site-packages` empty while metadata.json claimed
  success. Installs now use `uv pip install --python {venv}/bin/python` (or
  `Scripts/python.exe` on Windows) and verify a `dist-info` directory lands
  for at least one resolved package before writing metadata.
- `VenvManager::get_python_site_packages_path` returns the real per-version
  Unix layout (`lib/pythonX.Y/site-packages`) instead of the fictional
  `lib/python/site-packages`, so generated `PYTHONPATH` entries point at a
  directory Python will actually import from. Callers pass the resolved
  Python version through.

### Changed
- Updated `docs/user-guide.md` and `docs/architecture.md` to match the
  current Houdini manifest shape (`hpath` + `HoudiniEnvValue` prepend) and
  the real venv layout. The old examples showed `hpm_managed`/`hpm_package`
  fields and a `generate_houdini_manifest` function that were removed in
  0.7.0.

## [0.7.0] - 2026-04-19

### Breaking Changes
- `hpm install` now errors out when `[houdini]` `min_version` is unparseable or
  outside the supported range (Houdini 19/20/21) instead of silently falling
  back to Python 3.9. This previously masked the Houdini-21 mapping bug below.

### Fixed
- Houdini 21 with `min_version = "21"` (bare major) now correctly resolves to
  Python 3.11. Before, a bare major fell through to the default arm and
  produced a Python 3.9 venv, so C-extension packages (pymongo, watchdog, etc.)
  couldn't load under Houdini's Python 3.11 ABI.
- `hpm install` now writes per-package Houdini manifests to
  `.hpm/packages/{name}.json` with the shared venv's `site-packages` prepended
  onto `PYTHONPATH`. The previous implementation built the config in memory
  and discarded it, so `import qtpy` (and any other declared Python
  dependency) failed inside Houdini despite a successful install.
- Generated `PYTHONPATH` entries use `HoudiniEnvValue::prepend` and let Houdini
  pick the path separator, fixing the hardcoded Unix-only `:` / `$PYTHONPATH`
  that emitted malformed values on Windows.

### Changed
- `VenvManager::with_venvs_dir` and `PythonCleanupAnalyzer::with_venv_manager`
  let callers (primarily tests) route at an isolated venvs directory instead
  of the developer's real `~/.hpm/venvs/`. Flaky `test_end_to_end_python_workflow`
  and `test_cleanup_system_comprehensive` now use tempdirs.

### Removed
- `hpm_python::integration` module (`generate_houdini_package_json`,
  `update_package_json_with_python`, `extract_python_env_from_package_json`).
  The module produced a non-Houdini JSON shape and was only exercised by its
  own tests; Houdini manifest generation now lives in the install command.

## [0.6.0] - 2026-04-16

### Breaking Changes
- `hpm pack --key` (and `HPM_SIGNING_KEY`, and `signing.key_path` in global config) now expects a PKCS#8 PEM file instead of a 32-byte raw seed. Regenerate keys with `openssl genpkey -algorithm ed25519 -out signing.pem`.

### Added
- `HPM_SIGNING_KEY` accepts inline PEM content (detected by a leading `-----BEGIN` marker) in addition to a file path, so CI secret stores can inject the key as a plain string without writing a temp file.
- Documented the package-signing wire format in `docs/security.md`: Ed25519 over the archive bytes, signature emitted as standard base64 (RFC 4648), `keyId` = first 8 bytes of the public key hex-encoded.

## [0.5.2] - 2026-04-10

### Fixed
- Generated per-package Houdini manifest `hpath` now points at the package root instead of `<root>/otls`, so Houdini auto-discovers convention subdirectories (`desktop/`, `toolbar/`, `radialmenu/`, `python_panels/`, `viewer_states/`, `python3.11libs/pythonrc.py`, `keymaps`, etc.) instead of only loading HDAs

## [0.5.1] - 2026-04-05

### Fixed
- Flaky CLI tests that mutated the process-wide current directory now serialize via a shared mutex, eliminating races under parallel test execution

## [0.5.0] - 2026-04-05

### Added
- `hpm pack` now auto-generates a Houdini-native `{slug}.json` in the archive if one doesn't already exist, making HPM packages directly usable by Houdini's built-in package system
- `HoudiniNativePackage` and `HpackageMetadata` types for representing Houdini-native package metadata

## [0.4.0] - 2026-03-31

### Breaking Changes
- Package identity is now a scoped path (`creator/slug`) instead of a flat name
- `PackageInfo` has a new required `path` field and `name` is now a freeform display name
- `PackageManifest::new()` requires a `path` parameter
- `PackageTemplate::new()` no longer takes a `name` parameter
- Existing `hpm.toml` files without a `path` field will fail validation

### Added
- Scoped package paths: packages are identified by `creator/slug` (e.g. `acme/rock-tools`)
- Version-qualified paths use `@`: `creator/slug@1.0.0`
- `PackageInfo::identifier()`, `creator()`, `slug()` helper methods
- `PackageManifest::is_valid_package_path()` and `is_valid_slug()` validation
- Git registry index supports scoped paths (`creator/slug.json` layout)
- API registry encodes scoped path segments individually in URLs
- Storage supports nested `creator/slug@version/` directory layout

### Changed
- Dependencies in `hpm.toml` use scoped paths as keys: `"creator/slug" = "1.0.0"`
- Archive and cache filenames replace `/` with `-` for flat naming
- `hpm init` generates both `path` and `name` fields in `hpm.toml`

## [0.3.2] - 2026-03-26

### Fixed
- Handle platform-specific builds in registry `get_version`
- Make asset uploads idempotent, improve unwrap safety

## [0.3.0] - 2026-03-25

### Added
- `[native]` section in `hpm.toml` for declaring platform-specific files
- `hpm pack --platform` flag for producing per-platform archives
- `Platform` type with support for `linux-x86_64`, `macos-universal`, `windows-x86_64`
- Auto-detection of host platform when packing native packages
- `platform` field on registry entries for future install-time platform selection

## [0.1.0] - Initial Release

### Package Management
- `hpm init` - Package initialization with standard and bare templates
- `hpm add` - Add dependencies (registry, path sources) with version specifications
- `hpm remove` - Remove dependencies from manifest
- `hpm install` - Install all dependencies with lock file support (`--frozen-lockfile` for CI)
- `hpm update` - Update dependencies to latest compatible versions
- `hpm list` - List dependencies with tree view
- `hpm check` - Validate package configuration
- `hpm pack` - Create signed package archives
- `hpm clean` - Remove orphaned packages and virtual environments
- `hpm audit` - Security audit on dependencies
- `hpm completions` - Shell completion generation (bash, zsh, fish, powershell)

### Dependency Resolution
- PubGrub-based resolver with conflict learning and backtracking
- Lock file (`hpm.lock`) with pinned versions and checksums
- Registry, path, and URL dependency sources

### Python Integration
- Virtual environment isolation with content-addressable sharing
- UV-powered dependency resolution
- Automatic Python version mapping based on Houdini version
- PYTHONPATH injection via generated Houdini `package.json`

### Storage
- Global package storage in `~/.hpm/packages/`
- Content-addressable Python venvs in `~/.hpm/venvs/`
- Project-aware cleanup with orphan detection

### Security
- SHA-256 checksums for package verification
- Ed25519 package signing and verification
- Pure Rust TLS (rustls) for all network communication
