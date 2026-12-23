# Versioned scaffold templates

The AXVORA CLI (`axvora/apps/cli`) renders project, service and resource
scaffolds from Rust string literals compiled into the binary. Those literals
are not independently versioned, so this repository keeps a canonical,
checksummed copy of each one under `templates/`:

- `templates/manifest.json` records, per template, an `id`, a semantic
  `version`, the canonical `path`, the CLI `source.file` and `source.anchor`,
  and the expected `sha256`/`bytes`.
- `template_set_version` versions the set as a whole.
- `templates/cli/**/*.tpl` holds the decoded literal exactly as the CLI uses
  it (including `{placeholders}` and `{{escaped}}` braces).

`axvora-integration-tools check-templates` extracts each literal from the CLI source at its
anchor, decodes it like Rust would, and fails when it drifts from the versioned
copy or the manifest checksum. It is stdlib-only, reads source without
building or running the CLI, and resolves the sibling checkout relatively
(`../axvora/apps/cli`) unless `--cli-root` is passed.

```sh
just templates-check                  # self-test + drift check
cargo run --locked -p axvora-integration-tools -- check-templates --update   # refresh copies; bumps patch versions on change
```

The `--self-test` mode proves the checker with temporary fixtures: matching
input passes, embedded drift, versioned drift, a missing anchor and a malformed
manifest are all rejected, and `--update` bumps the patch version.

## Topology coverage

Executable examples cover the supported composition topologies:

| Topology | Example | Test |
|---|---|---|
| Minimal (one service, no infrastructure) | `examples/minimal` | `examples/minimal/tests/http_smoke.rs` |
| Modular monolith (multiple dependent services, one process) | `examples/modular-monolith` | `examples/modular-monolith/tests/monolith_smoke.rs` |
| Hybrid (in-process service calling an independent HTTP process) | `examples/hybrid` | `examples/hybrid/tests/hybrid.rs` |

Run all three with `just examples-check`.
