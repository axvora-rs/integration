# Deployment evidence: local container and split services

Requirements: **V-EVID-02** ("Deployment evidence for local container and split
services") and the functional-interaction part of **V-DEP-03** ("Compose
deployment topology").

Reference project: `examples/postgres-app/` (AXVORA PostgreSQL starter).
Stack file: `examples/postgres-app/docker-compose.stack.yml` (app, PostgreSQL,
Redis, Mailpit, MinIO). Verified on 2026-12-22 with Docker + Compose v5.6.1 on
macOS/arm64.

Everything below was run under a disposable Compose project
(`-p axvora-deploy-evidence`) with disposable volumes and loopback-only
published ports supplied by a temporary override file kept outside the repo.
Credentials came only from environment variables and are not reproduced here.
The stack was torn down with `down -v` and confirmed to leave no containers,
volumes, or networks behind; pre-existing containers were not touched.

## Modes exercised

| Mode | How | Result |
|---|---|---|
| Runs locally | Host binary built outside the ecosystem tree (`cargo build --locked --offline`), live smoke test `tests/pg_smoke.rs` against the containerized PostgreSQL | PASS: `1 passed` |
| Runs as a container | `docker compose ... build app` then `up -d --wait app` | PASS: image built, container healthy, HTTP endpoints answered |
| Runs as split services | Compose stack with app + PostgreSQL + Redis + Mailpit + MinIO as separate services | PASS: all services up/healthy |

## Provider interactions

Compose declares exactly PostgreSQL, Redis, Mailpit, and MinIO (plus the app).
Each was exercised for real, not just checked for a healthy container.

### PostgreSQL 17.12 (verified)

- Direct SQL through `psql` in the container: `SELECT version()`,
  `CREATE TABLE evidence_probe`, `INSERT ... RETURNING id, note`,
  `SELECT count(*)`, `DROP TABLE` all succeeded.
- Application path: the app container connected through `ProviderRegistry`,
  ran `health_check`, applied `migrations/`, and served requests. The
  host-built binary did the same in the smoke test (spawns the real binary,
  asserts `/health/live` 200, `/ready/db` 200, `POST /items` 201,
  empty-name 422, `GET /items` 200 with the created row).

### Application (verified)

Against the containerized PostgreSQL, from the app container:

```
GET  /health/live   -> 200  liveness: Healthy
GET  /ready/db      -> 200  {"status":"ready"}
POST /items         -> 201  {"id":1,"name":"compose"}
POST /items (empty) -> 422  {"error":"name must be 1..=100 characters","status":422}
GET  /items?limit=10 -> 200  [{"id":1,"name":"compose"}]
```

### Redis 7 (verified)

Direct RESP over the published port from the host (no `redis-cli` on the host):

```
SET axvora:ev1 redis-verified -> +OK
GET axvora:ev1               -> $14 redis-verified
DEL axvora:ev1               -> :1
PING                         -> +PONG
```

Note: an earlier attempt used a wrong RESP byte count (`$13` for a 14-byte
value); it was diagnosed and re-run with correct framing rather than retried
blindly.

### Mailpit (verified)

- Sent an SMTP message from the host with Python `smtplib` to the published
  SMTP port (`send_message` returned successfully).
- Read it back through the Mailpit HTTP API:
  `GET /api/v1/messages` returned `total: 1` with the expected Subject
  ("axvora deployment evidence"), From, and To.

### MinIO (verified)

- `GET /minio/health/live` from the host: HTTP 200.
- S3 round trip inside the MinIO container using `mc`:
  `mc alias set`, `mc mb evidence`, `mc cp` an object, `mc cat` returned the
  exact content, `mc ls` showed the object (26 B).

## Providers not tested

None of the declared Compose providers were left unexercised. Other AXVORA
providers (MySQL/MariaDB, OpenBao, S3/Azure, LDAP/OIDC, ...) are supported by
the ecosystem but are **not declared by this stack**, so they were not
invented or tested here.

## External requirements and notes

- Docker daemon and Docker Compose are required; builds pull the
  `rust:1.94-bookworm` / `debian:bookworm-slim` base images.
- Required secrets (`STARTER_PG_PASSWORD`, `MINIO_ROOT_PASSWORD`) must be set
  in the environment; the compose files refuse to start without them.
- Host build inside this ecosystem tree fails under `--locked` because the
  root patch table rewrites AXVORA dependencies and makes the app's committed
  `Cargo.lock` stale. That is the documented cross-repo behaviour; building a
  copy outside the tree (no patch table) with `--locked --offline` succeeds.
  The container build is unaffected because the Docker build context excludes
  the root `.cargo/config.toml`.
- `app` service in the stack has no `healthcheck` of its own; readiness is
  exposed at `/ready/db`. The other four services declare health checks.

## Drill 2026-12-23: build, failure recovery, rollback, timings

Advancing **V-DEP-03**, **V-EVID-02** and **V-DX-14** with a fresh run of the
same reference project. Disposable Compose project `axvora-deploy-drill`,
loopback-only published ports on high ports (18300 app, 18332 PostgreSQL,
18379 Redis, 18325/18326 Mailpit, 18301/18302 MinIO) supplied by a temporary
override file outside the repo, disposable (anonymous) volumes, credentials
from a mode-0600 env file that is not reproduced here. No pre-existing
container, volume or network was touched, and no git commit/tag was made.

### Environment (documented hardware)

| Item | Value |
|---|---|
| Machine | Apple M5 Max, 18 CPU cores, 48 GiB RAM |
| OS | macOS 27.4 (arm64) |
| Docker Engine | 29.10.2 (Docker Desktop, aarch64) |
| Docker Compose | v5.6.1 |
| Base images | `rust:1.94-bookworm` (build), `debian:bookworm-slim` (runtime) |
| PostgreSQL | 17.12 (alpine, aarch64-musl) |

Stack file `examples/postgres-app/docker-compose.stack.yml`, override
`override.yml` (ports only), run from `examples/postgres-app/`.

### 1. Build and bring up

```sh
docker compose -p axvora-deploy-drill --env-file drill.env \
  -f docker-compose.stack.yml -f override.yml build app
docker compose -p axvora-deploy-drill --env-file drill.env \
  -f docker-compose.stack.yml -f override.yml up -d --wait
```

Observed: build exit 0 in **25 s** (Docker layer cache warm from the earlier
2026-12-22 run; not a cold build). `up -d --wait` exit 0 in **31 s**, with
postgres, redis, mailpit, minio all `Healthy` and app `Healthy` (see gap: app
has no healthcheck, so Compose treats "running" as healthy).

### 2. Health checks and providers

```
GET  /health/live                -> 200  liveness: Healthy
GET  /ready/db                  -> 200  {"status":"ready"}
POST /items {"name":"drill"}     -> 201  {"id":1,"name":"drill"}
GET  /items?limit=10             -> 200  [{"id":1,"name":"drill"}]
psql SELECT version()           -> PostgreSQL 17.12 ... aarch64-unknown-linux-musl
PING (RESP on 18379)             -> +PONG
GET  mailpit :8025/api/v1/messages -> 200
GET  minio :9000/minio/health/live  -> 200
```

All five declared services were up and healthy; the four declared provider
health checks answered.

### 3. Failure recovery (PostgreSQL down)

```sh
docker stop axvora-deploy-drill-postgres-1
```

| Request | Result while PostgreSQL was down |
|---|---|
| `GET /ready/db` (x3) | 503 `{"error":"database not ready","status":503}`, 78 ms / 4 ms / 7 ms |
| `GET /health/live` | 200, 3 ms (liveness unaffected) |
| `POST /items` | 503 `{"error":"database unavailable","status":503}`, 6 ms |
| `GET /items` | 503 `{"error":"database unavailable","status":503}`, 6 ms |

The app fails closed: readiness is not-ready, requests return bounded 503
errors in milliseconds (no hang, no 5xx stack trace, no credential leak),
liveness stays up.

```sh
docker start axvora-deploy-drill-postgres-1
```

PostgreSQL was healthy again after ~3 s; `/ready/db` returned 200
`{"status":"ready"}` within ~1 s of that, and `POST /items` -> 201,
`GET /items` -> 200. Recovery required no app restart.

### 4. Rollback drill

The working image was tagged as the previous release, a second image was
built from a one-line source change (a startup log marker) and tagged as the
candidate, the Compose image reference was switched, and then rolled back:

```sh
docker tag axvora-deploy-drill-app:latest axvora-deploy-drill-app:release-prev
# edit src/main.rs: add tracing::info!("release-candidate build for rollback drill")
docker compose ... build app
docker tag axvora-deploy-drill-app:latest axvora-deploy-drill-app:release-candidate
# rollback.yml: app.image = axvora-deploy-drill-app:release-candidate
docker compose ... -f rollback.yml up -d --wait app
# rollback.yml: app.image = axvora-deploy-drill-app:release-prev
docker compose ... -f rollback.yml up -d --wait app
```

| Step | Image id | `/ready/db` | `POST /items` | Marker in logs |
|---|---|---|---|---|
| Candidate | `sha256:0b70d4ee…` | 200 | 201 `{"id":3,...}` | 1 |
| Rolled back | `sha256:36f72856…` | 200 | 201 `{"id":4,...}` | 0 |

The candidate rebuild took **28 s** (dependency layers cached, only the app
crate recompiled). After rollback the container ran the previous image id,
the candidate marker was gone, and the API still worked. The source change
was then reverted (file clean again).

### 5. Timings (V-DX-14 inputs)

| Measurement | Value |
|---|---|
| `docker compose build` start -> image built (warm cache) | 25 s |
| `up` start -> all services up/healthy (`--wait` return) | 31 s |
| `up` start -> first `GET /health/live` 200 | 30 s |
| Candidate rebuild (one source line changed) | 28 s |

These are single-host, loopback-only numbers on the hardware above; they are
inputs to the "fifteen-minute first deployment" target, not a substitute for
it. The five-minute first-app target (V-DX-13) was not measured here.

### 6. Teardown

```sh
docker compose -p axvora-deploy-drill ... down -v --remove-orphans
docker rmi axvora-deploy-drill-app:{latest,release-prev,release-candidate}
```

After teardown: 0 containers, 0 volumes, 0 networks and 0 images with the
`axvora-deploy-drill` project/name; `docker ps` showed 0 running containers
(the pre-existing stopped containers were untouched).

### Gaps

- Build timing is warm-cache (25 s); a cold build was not measured and would
  be much longer (full Rust release build).
- The `app` service declares no Compose `healthcheck`, so `--wait`'s
  "Healthy" for app means "running"; real readiness was verified with curl.
- Only the PostgreSQL dependency was failed over. Redis, Mailpit and MinIO
  are in the stack and healthy but are not wired into this starter's request
  path, so their outage was not exercised against the app.
- Rollback switch time was not separately timed (one app-only recreate).
- Production orchestration, multi-host and load behaviour are out of scope of
  this local evidence; only one machine/architecture was measured.
