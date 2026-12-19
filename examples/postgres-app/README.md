<div align="center">

# AXVORA PostgreSQL Starter

**Minimal REST API on PostgreSQL using pinned AXVORA revisions.**

[![License](https://img.shields.io/badge/License-Apache%202.0-2563eb?style=flat-square)](../../../LICENSE)
[![MSRV](https://img.shields.io/badge/MSRV-1.94-d97706?style=flat-square)](Cargo.toml)

</div>

---

A runnable starter demonstrating AXVORA capabilities:
AXVORA host HTTP service + `axvora-db` PostgreSQL provider, health
checks, SQLx migrations, input validation, bounded listing, and a
transactional insert (transaction rollback on error). Authentication,
authorization, tenancy, and messaging are **not** included — they are
not needed for this slice and are not simulated.

> Status: pre-1.0 (`0.1.x`). The ecosystem is **not certified for
> production**; this starter inherits that status. See the
> [implementation status](https://github.com/axvora-rs/axvora/blob/master/docs/implementation-status.md).

## Why standalone?

This directory is deliberately not a member of the integration workspace.
Its AXVORA dependency is pinned to the same public commit as integration.
The lockfile records the complete resolved dependency graph.

## Prerequisites

- Rust 1.94+
- Docker (for the local PostgreSQL below), or any reachable PostgreSQL 14+

## Run it

```sh
export STARTER_PG_PASSWORD=local-demo-password   # local demo only
docker compose up -d
docker compose exec postgres pg_isready -U starter -d starter_db

DATABASE_URL="postgres://starter:${STARTER_PG_PASSWORD}@127.0.0.1:55432/starter_db" \
AXVORA_DATABASE_TLS_MODE=disabled \
cargo run
```

`AXVORA_DATABASE_TLS_MODE=disabled` is for the **loopback demo database
only** (it has no TLS certificate). The default is verify-identity —
the provider refuses unverifiable TLS. Never disable TLS verification
beyond a local throwaway database. `DATABASE_URL` is required; there
are no default credentials anywhere in this starter.

In another terminal (default listener `127.0.0.1:3000`):

```sh
curl localhost:3000/health/live    # host-provided liveness
curl localhost:3000/ready/db       # {"status":"ready"} (503 if DB down)
curl -X POST localhost:3000/items -H 'content-type: application/json' \
  -d '{"name":"first"}'            # 201 {"id":1,"name":"first"}
curl -X POST localhost:3000/items -H 'content-type: application/json' \
  -d '{"name":""}'                 # 422 {"error":"name must be 1..=100 characters",...}
curl "localhost:3000/items?limit=10"
```

On startup the binary connects through `ProviderRegistry`, runs
`health_check`, applies `migrations/` (idempotent SQLx migrations),
then serves. Shutdown is the host's graceful signal handling;
`Ctrl-C` exits cleanly.

## Test (live PostgreSQL, end to end)

```sh
docker compose up -d
AXVORA_TEST_DATABASE_URL="postgres://starter:${STARTER_PG_PASSWORD}@127.0.0.1:55432/starter_db" \
  cargo test --test pg_smoke -- --nocapture
# 1 passed (in ~0.3 s warm, after build)
```

Without `AXVORA_TEST_DATABASE_URL` the test prints a SKIP line and
passes vacuously — that is **not** live evidence. Always read the output.


## Configuration

| Variable | Required | Default | Notes |
|---|---|---|---|
| `DATABASE_URL` | yes | — | `postgres://…`; refused when unset |
| `AXVORA_DATABASE_TLS_MODE` | no | `verify-identity` | `disabled` (loopback demo only), `prefer`, `require`, `verify-ca` |
| `AXVORA_LISTEN_ADDR` | no | `127.0.0.1:3000` | host listener |
| `RUST_LOG` | no | `info` | structured logging filter |

## Layout

- `src/main.rs` — composition root: registry connect → health → migrate → host service (`/items` GET/POST with validation + transactional insert, `/ready/db`)
- `migrations/` — `20261215000001_create_items.{up,down}.sql` (`items(id, name, created_at)`, name length checked in SQL too)
- `tests/pg_smoke.rs` — spawns the real binary against a real database; asserts health, readiness, create/list, and 422 validation
- `docker-compose.yml` — disposable PostgreSQL 17 (password via env, refused without it)

## Limitations (by design)

- No authN/Z, tenancy, audit, or messaging in this slice.
- Errors from the provider are deliberately opaque (no URLs/credentials in logs or responses).
- Listing is bounded (`limit` clamped 1..=500); no pagination cursors.
- Single-database, single-process demo; production topology is yours to add.

## License

Apache-2.0.
