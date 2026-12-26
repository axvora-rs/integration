# Changelog

All notable changes to this project are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.2.3] - 2026-12-26

Engineering quality & release checkpoint. Patch-line candidate on top of published `0.2.2`.

### Added

- Enterprise-app backend example; contract helpers migrated to
  `RouteContract::new`.

### Changed

- Coordinated workspace version bump to `0.2.3`; all peer revisions
  repinned to the `0.2.3` checkpoint commits in dependency order.

### SemVer

- `cargo semver-checks` vs published `0.2.2`: pass.

## [0.2.2] - 2026-12-24

Foundation Consolidation & Developer Adoption. Integration examples and conformance workspace version alignment.

### Changed

- Coordinated workspace version bump to `0.2.2`.
- Pool isolation probe coverage for final-review gates.

## [0.0.1] - 2026-12-19

### Added

- Initial `0.0.1` release.
- Initial commit (`9d16312`).

### Changed

- Pin first-party dependencies to 0.0.1 commits (`39dfd09`).
- Rename default branch from main to master (`3386f9d`).
- Record first-party git sources in lockfiles (`dce7456`).
- Refresh ecosystem snapshot pins to 0.0.1 commits (`0a97f34`).

[Unreleased]: https://github.com/axvora-rs/integration/compare/v0.2.2...HEAD
[0.2.2]: https://github.com/axvora-rs/integration/releases/tag/v0.2.2
[0.0.1]: https://github.com/axvora-rs/integration/releases/tag/v0.0.1
