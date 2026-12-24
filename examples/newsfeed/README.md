# Newsfeed reference example

A small, offline newsfeed that demonstrates three AXVORA composition
patterns together:

- **OIDC authentication** with `axvora-auth`'s `OidcVerifier` (issuer and
  audience are both required) and `OidcLogin` for Authorization Code + PKCE
  login initiation.
- **Explicit authorization** for every article route using `axvora-authz`
  RBAC: deny-by-default, named actions (`read`, `write`, `publish`,
  `moderate`), and tenant-scoped resources. A token without a tenant is
  rejected; a row belonging to another tenant is reported as `404`.
- **Mail only when needed** through the replaceable
  `axvora-notifications` `Transport` trait. Publishing sends exactly one
  email; drafts, reads and moderation send none. The default build captures
  mail in memory; SMTP and Mailgun are compiled in only behind features.
- **SQLite persistence** through the `axvora-db` `SqliteProvider`, with
  SQLx file migrations and parameterized, tenant-scoped, bounded queries.
  Optional `--features postgres` switches the binary to PostgreSQL
  (`PostgresProvider` + `DatabaseHandle` transactions) when
  `AXVORA_DATABASE_URL` is a `postgres://` / `postgresql://` URL.
- **Transactional publish/moderate**: status CAS runs inside a SQL
  transaction (`ArticleStore::transition_tx`).

## Module layout

| Module | Responsibility |
|---|---|
| `src/contracts.rs` | Domain and wire types (`Article`, `ArticleStatus`, DTOs) |
| `src/store.rs` | Dialect-agnostic `ArticleStore` contract |
| `src/master_data.rs` | Tenant-scoped SQLite repository |
| `src/master_data_postgres.rs` | Tenant-scoped PostgreSQL repository (`postgres` feature) |
| `src/feed.rs` | Use cases and lifecycle transitions |
| `src/auth.rs` | OIDC verification and login initiation |
| `src/authz.rs` | RBAC policy, actions, tenant checks |
| `src/mail.rs` | `Transport`-backed notifications |
| `src/http.rs` | Router, extractors, explicit authorization, error mapping |

## Test (no services required)

From `integration/`:

```sh
cargo test -p example-newsfeed --all-features
```

The tests generate an ephemeral EC key in-process, sign real JWTs, and run the
real `OidcVerifier` against a static JWKS. Persistence is SQLite in memory and
mail is captured by `MemoryTransport`.

The suite covers: authenticated happy path, unauthenticated/invalid token
rejection (including wrong issuer/audience and expired credentials), role
denial, cross-tenant rejection, moderation, transactional publish + rollback
proof, login URL generation, the OIDC callback (code exchange, nonce
validation, single-use state), and the captured mail.

## Live trust chain (Keycloak + PostgreSQL)

Ignored by default. Demonstrates one coherent application path:

Real OIDC → Authentication → Identity → Authorization → Tenant Scope →
Business Use Case → Repository → Transaction → Real PostgreSQL.

```sh
./examples/newsfeed/scripts/run-live-trust-chain.sh
```

Or export disposable service env vars and run:

```sh
cargo test -p example-newsfeed --features postgres,oidc-http \
  --test live_trust_chain -- --ignored --test-threads=1
```

A passing offline suite is not a substitute for this live composition evidence.

When minting Keycloak tokens for this app, assign **one** newsfeed role per
principal. The reference `reader` role carries explicit denies on
`write`/`publish`/`moderate`; combining `reader` with `author` on the same
token lets those denies veto author grants (deny-wins RBAC).

## Lint and format

```sh
cargo fmt --all -- --check
cargo clippy -p example-newsfeed --all-targets --all-features -- -D warnings
```

## Run

The binary requires explicit configuration; there are no default credentials
or issuer values.

```sh
export AXVORA_DATABASE_URL='sqlite://newsfeed.db?mode=rwc'
export AXVORA_OIDC_ISSUER='https://issuer.example/realms/acme'
export AXVORA_OIDC_AUDIENCE='newsfeed-api'
export AXVORA_OIDC_JWKS_FILE='/path/to/jwks.json'   # or AXVORA_OIDC_JWKS_JSON
export AXVORA_OIDC_CLIENT_ID='newsfeed'
export AXVORA_OIDC_REDIRECT_URI='https://app.example/callback'
export AXVORA_OIDC_AUTHORIZATION_ENDPOINT='https://issuer.example/realms/acme/protocol/openid-connect/auth'
export AXVORA_OIDC_TOKEN_ENDPOINT='https://issuer.example/realms/acme/protocol/openid-connect/token'
cargo run -p example-newsfeed --features oidc-http
```

`oidc-http` enables the real HTTP token-endpoint client for the login callback.
Without it the callback fails closed (`503`) while `/login` and bearer-token
authentication keep working offline.

## API

All article routes require `Authorization: Bearer <jwt>`.

| Method | Path | Action | Roles |
|---|---|---|---|
| `GET` | `/login` | none (public) | - |
| `GET` | `/callback?code=&state=` | none (public, OIDC) | - |
| `GET` | `/articles?limit=20` | `read` | reader, author, moderator |
| `POST` | `/articles` | `write` | author |
| `GET` | `/articles/{id}` | `read` | reader, author, moderator |
| `POST` | `/articles/{id}/publish` | `publish` | author |
| `POST` | `/articles/{id}/moderate` | `moderate` | moderator |

The token must carry a `tenant` claim. Standard `roles` and `tenant` claims are
mapped onto the `Principal` by the JWT verifier; an `email` claim, when present,
is used as the notification recipient (the subject is used otherwise).

## Real mail providers

```sh
# SMTP
AXVORA_SMTP_HOST=127.0.0.1 AXVORA_SMTP_PORT=2525 AXVORA_SMTP_FROM=news@example.test \
  cargo run -p example-newsfeed --features smtp

# Mailgun
AXVORA_MAILGUN_DOMAIN=mg.example.test AXVORA_MAILGUN_API_KEY=... AXVORA_MAILGUN_FROM=news@example.test \
  cargo run -p example-newsfeed --features mailgun
```

The login callback stores state, nonce and the PKCE verifier server-side
(bounded to 1024 outstanding attempts), removes the entry on use, and calls
`OidcLogin::complete` to exchange the code and verify the ID token.
