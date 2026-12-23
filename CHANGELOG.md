# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Release target

- `0.2.1` - Stabilization & Hardening (supersedes the unpublished `0.0.2`).

### Added

- CI, SBOM workflows and supply-chain checks (`324b805`)
- Executable examples across topologies (`83adb68`)
- Shared catalog service (`1be783e`)
- Benchmarks, budgets and performance evidence (`c1344af`)
- Provider contracts (`5bccb17`)
- Versioned project templates (`b1b2b0c`)
- Deployment and DX evidence (`2adbd8a`)
- Root task runner (`901f439`)

### Changed

- Workspace dependency lockfile refresh (`12952bd`)
- Coordinated workspace version bump to `0.0.2` (superseded by the `0.2.1` stabilization release) (`4a476b3`)
- Version policy: `0.0.1 -> 0.0.2 -> 0.2.1` is authoritative; the crates.io `0.1.0`/`0.2.0` artifacts are premature and preserved, never yanked.

## [0.0.1] - 2026-12-19

### Added

- Initial `0.0.1` release.
- Initial commit (`9d16312`).

### Changed

- Pin first-party dependencies to 0.0.1 commits (`39dfd09`).
- Rename default branch from main to master (`3386f9d`).
- Record first-party git sources in lockfiles (`dce7456`).
- Refresh ecosystem snapshot pins to 0.0.1 commits (`0a97f34`).

[Unreleased]: https://github.com/axvora-rs/integration/compare/v0.0.1...HEAD
[0.0.1]: https://github.com/axvora-rs/integration/releases/tag/v0.0.1
