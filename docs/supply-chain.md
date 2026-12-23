# Supply chain: SBOM generation (V-SC-04)

Requirement `V-SC-04` (integration, P1) from `note/vision/registry.json`:

- CycloneDX SBOM is generated.
- Lockfile is unchanged.
- Artifact is uploaded.

## Tooling

| Path | Purpose |
| --- | --- |
| `scripts/generate-sboms.sh` | Runs `cargo cyclonedx` in each of the 12 repositories, snapshots `Cargo.lock`, compares sha256 before/after, restores any rewrite, moves SBOMs into the build directory, and exits non-zero if any lockfile changed or generation failed. |
| `axvora-integration-tools check-sbom` | Stdlib-only structural validator (`bomFormat`, `specVersion`, non-empty well-formed `components`). Has `--self-test`. |
| `justfile` | `just sbom` (generate), `just sbom-check` (self-test + validate artifacts). |
| `.github/workflows/sbom.yml` | Checks out the ecosystem, runs the generator, validates, and uploads the artifacts on `workflow_dispatch` and `release: published`. |

Generated artifacts go to the gitignored build directory
`integration/target/sbom/<repo>/<relative package path>/bom.json`, with a
per-repo `summary.tsv`. Nothing is committed.

## Command

```sh
cd integration
bash scripts/generate-sboms.sh
```

CycloneDX JSON, spec version 1.5, all features, all targets, one BOM per
workspace member.

## Result (2026-12-22)

35 SBOMs across 12 repositories. `cargo-cyclonedx` exit code 0 for every repo.

```
repo         sboms  Cargo.lock sha256 before -> after generation              result
axvora         2    cc261ea8e91314d3020f14048a53f352e8351f3033731be2a8ecb8ec5530173c  unchanged
foundation     1    c37f53c8c4be654703eb6dac814eb473fb92b26d2b6e52ca5331c3e3ce02f367  unchanged
runtime        5    e97504418bce25f558b80fb33adbedd348278128870de703810ba575912f1572  unchanged
data           2    bcd85f421c10067c9ab8b5a5fc2573885ccd47a6970cdf7e0727f356e912c6e2  unchanged
ai             1    b626bd55d0d37960e3bc66f189113adf9a754bc9ff6665e2aa010882b43f53eb  unchanged
crypto         1    d03de03110ba7fd37e265e763887e8510095edcb4778474d81d337b5f929ea48  CHANGED, restored
                    -> 5399aea5aa1e9c877e1f943aee251ec0eea066a9ae7f9cba7fc1aac5677a4a4e
identity       3    17bd6dc681a9719d31b04f176d8d2040b0cfd32c89deed6b4fea595d3a55588f  unchanged
messaging      2    a50d542b0c2a3ab4a2f24b2b54cbcfb575890811c5f90f8a1630665ffaa9873a  CHANGED, restored
                    -> 3bc6fe437b74c2e7c41f552fe7d1e138ec1012b59d4786c1a78755b0d3e4edf4
storage        2    27131e11ba3a0e7b8dd1fd26867ac97c2c6b9a67597dd64b61047321929fe2fe  unchanged
enterprise     8    241427dc10a3f908b823ccc0c9feb2357533bbfda334fefca1f1991cd1904e2a  unchanged
harness        1    f759388888f56aaf438356954f1ba1fefd14cf662c578894457ab986da83b752  unchanged
integration    7    565517588d5dee432371236fd57c356541f54ed71a61cc62e73000b410f85e2c  unchanged
```

Every `Cargo.lock` on disk now equals its recorded "before" hash (verified
after the run).

Validation: `cargo run --locked -p axvora-integration-tools -- check-sbom --self-test` passes 9 cases;
`cargo run --locked -p axvora-integration-tools -- check-sbom target/sbom` validated 35 SBOMs / 6277
components.

## Findings

- `crypto` and `messaging` are the only repositories where `cargo-cyclonedx`
  rewrites `Cargo.lock`: it appends `[[patch.unused]]` entries (and drops one
  unused `source` line in `crypto`). This comes from the ecosystem-root
  `.cargo/config.toml` patch table, which lists crates those graphs do not use.
  The script restores the file and reports `CHANGED(restored)`, exiting 1; it
  does not silently accept the rewrite.
- In CI the local patch table is absent (dependencies resolve from their
  declared git sources), so no rewrite is expected there.

## Remaining gaps

- The workflow has not run in real CI: the product remotes are empty pending
  publication authorization, so "Artifact is uploaded" is exercised by the
  workflow definition and local artifact generation, not a live run.
- Locally, `just sbom` exits non-zero because of the `crypto`/`messaging`
  patch-table churn above; their SBOMs are still generated and valid.
