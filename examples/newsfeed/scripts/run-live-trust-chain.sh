#!/usr/bin/env bash
# Start disposable Postgres + Keycloak, mint tenant-scoped tokens, run
# example-newsfeed live_trust_chain (ignored) tests.
#
# Usage (from integration/):
#   ./examples/newsfeed/scripts/run-live-trust-chain.sh
#
# Requires: docker, curl, jq, cargo. Cleans up containers on exit.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../../.." && pwd)"
SCRATCH="${AXVORA_LIVE_SCRATCH:-${TMPDIR:-/tmp}/axvora-newsfeed-live-$$}"
mkdir -p "$SCRATCH"

PG_NAME="axvora-newsfeed-pg-$$"
KC_NAME="axvora-newsfeed-kc-$$"
PG_PORT="${AXVORA_CI_POSTGRES_PORT:-$((55000 + RANDOM % 1000))}"
KC_PORT="${AXVORA_CI_OIDC_PORT:-$((56000 + RANDOM % 1000))}"
PG_PASSWORD="newsfeed_ci_only"
KC_ADMIN_PASSWORD="admin_ci_only"
USER_PASSWORD="user_ci_only"
REALM="newsfeed-trust"
CLIENT_ID="newsfeed-api"
AUDIENCE="newsfeed-api"

cleanup() {
  docker rm -f "$PG_NAME" "$KC_NAME" >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "==> Postgres on 127.0.0.1:${PG_PORT}"
docker run -d --rm --name "$PG_NAME" \
  -e POSTGRES_USER=newsfeed \
  -e POSTGRES_PASSWORD="$PG_PASSWORD" \
  -e POSTGRES_DB=newsfeed \
  -p "127.0.0.1:${PG_PORT}:5432" \
  postgres:17-alpine >/dev/null

echo "==> Keycloak on 127.0.0.1:${KC_PORT}"
docker run -d --rm --name "$KC_NAME" \
  -e KEYCLOAK_ADMIN=admin \
  -e KEYCLOAK_ADMIN_PASSWORD="$KC_ADMIN_PASSWORD" \
  -p "127.0.0.1:${KC_PORT}:8080" \
  quay.io/keycloak/keycloak@sha256:be6a86215213145bfb4fb3e2b3ab982a806d00262655abdcf3ffa6a38d241c7c \
  start-dev >/dev/null

KC_BASE="http://127.0.0.1:${KC_PORT}"
PG_URL="postgres://newsfeed:${PG_PASSWORD}@127.0.0.1:${PG_PORT}/newsfeed"

echo "==> Waiting for Postgres"
for _ in $(seq 1 60); do
  if docker exec "$PG_NAME" pg_isready -U newsfeed -d newsfeed >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
docker exec "$PG_NAME" pg_isready -U newsfeed -d newsfeed >/dev/null

echo "==> Waiting for Keycloak"
for _ in $(seq 1 90); do
  if curl -fsS "$KC_BASE/realms/master/.well-known/openid-configuration" >/dev/null 2>&1; then
    break
  fi
  sleep 2
done
curl -fsS "$KC_BASE/realms/master/.well-known/openid-configuration" >/dev/null

echo "==> Admin token"
ADMIN_TOKEN=$(curl -fsS -X POST "$KC_BASE/realms/master/protocol/openid-connect/token" \
  -H 'Content-Type: application/x-www-form-urlencoded' \
  -d "grant_type=password&client_id=admin-cli&username=admin&password=${KC_ADMIN_PASSWORD}" \
  | jq -r .access_token)
if [[ -z "${ADMIN_TOKEN}" || "${ADMIN_TOKEN}" == "null" ]]; then
  echo "failed to obtain Keycloak admin token" >&2
  exit 1
fi

auth_hdr=(-H "Authorization: Bearer ${ADMIN_TOKEN}" -H 'Content-Type: application/json')

echo "==> Create realm ${REALM}"
curl -fsS -X POST "$KC_BASE/admin/realms" "${auth_hdr[@]}" \
  -d "{\"realm\":\"${REALM}\",\"enabled\":true}" >/dev/null

echo "==> Enable unmanaged user attributes (tenant claim)"
PROFILE=$(curl -fsS "$KC_BASE/admin/realms/${REALM}/users/profile" \
  -H "Authorization: Bearer ${ADMIN_TOKEN}")
echo "$PROFILE" | jq '.unmanagedAttributePolicy = "ENABLED"' \
  | curl -fsS -X PUT "$KC_BASE/admin/realms/${REALM}/users/profile" "${auth_hdr[@]}" -d @- >/dev/null

echo "==> Realm roles"
for role in author reader moderator; do
  curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/roles" "${auth_hdr[@]}" \
    -d "{\"name\":\"${role}\"}" >/dev/null
done

echo "==> Client ${CLIENT_ID}"
curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/clients" "${auth_hdr[@]}" \
  -d "{
    \"clientId\": \"${CLIENT_ID}\",
    \"enabled\": true,
    \"publicClient\": true,
    \"directAccessGrantsEnabled\": true,
    \"standardFlowEnabled\": true,
    \"protocol\": \"openid-connect\",
    \"fullScopeAllowed\": true
  }" >/dev/null
CLIENT_UUID=$(curl -fsS "$KC_BASE/admin/realms/${REALM}/clients?clientId=${CLIENT_ID}" \
  -H "Authorization: Bearer ${ADMIN_TOKEN}" | jq -r '.[0].id')

add_mapper() {
  curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/clients/${CLIENT_UUID}/protocol-mappers/models" \
    "${auth_hdr[@]}" -d "$1" >/dev/null
}

add_mapper "{
  \"name\": \"audience\",
  \"protocol\": \"openid-connect\",
  \"protocolMapper\": \"oidc-audience-mapper\",
  \"config\": {
    \"included.custom.audience\": \"${AUDIENCE}\",
    \"access.token.claim\": \"true\",
    \"id.token.claim\": \"true\"
  }
}"
add_mapper '{
  "name": "tenant-attr",
  "protocol": "openid-connect",
  "protocolMapper": "oidc-usermodel-attribute-mapper",
  "config": {
    "user.attribute": "tenant",
    "claim.name": "tenant",
    "jsonType.label": "String",
    "id.token.claim": "true",
    "access.token.claim": "true",
    "userinfo.token.claim": "true",
    "aggregate.attrs": "false"
  }
}'
add_mapper '{
  "name": "roles-flat",
  "protocol": "openid-connect",
  "protocolMapper": "oidc-usermodel-realm-role-mapper",
  "config": {
    "claim.name": "roles",
    "jsonType.label": "String",
    "multivalued": "true",
    "id.token.claim": "true",
    "access.token.claim": "true",
    "userinfo.token.claim": "true"
  }
}'

create_user() {
  local username="$1"
  local tenant="$2"
  shift 2
  curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/users" "${auth_hdr[@]}" \
    -d "{
      \"username\": \"${username}\",
      \"enabled\": true,
      \"firstName\": \"News\",
      \"lastName\": \"Feed\",
      \"email\": \"${username}@example.invalid\",
      \"emailVerified\": true,
      \"requiredActions\": [],
      \"attributes\": {\"tenant\": [\"${tenant}\"]},
      \"credentials\": [{\"type\": \"password\", \"value\": \"${USER_PASSWORD}\", \"temporary\": false}]
    }" >/dev/null
  local user_id
  user_id=$(curl -fsS "$KC_BASE/admin/realms/${REALM}/users?username=${username}" \
    -H "Authorization: Bearer ${ADMIN_TOKEN}" | jq -r '.[0].id')
  local payload="["
  local first=1
  local role
  for role in "$@"; do
    local role_json
    role_json=$(curl -fsS "$KC_BASE/admin/realms/${REALM}/roles/${role}" \
      -H "Authorization: Bearer ${ADMIN_TOKEN}")
    if [[ $first -eq 0 ]]; then
      payload+=","
    fi
    first=0
    payload+="${role_json}"
  done
  payload+="]"
  curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/users/${user_id}/role-mappings/realm" \
    "${auth_hdr[@]}" -d "$payload" >/dev/null
}

echo "==> Users"
# Assign a single newsfeed role per user. The reference RBAC policy gives
# `reader` explicit denies on write/publish/moderate; combining reader+author
# on one principal lets those denies veto author grants.
create_user author-a acme author
create_user reader-a acme reader
create_user author-b beta author

ISSUER="${KC_BASE}/realms/${REALM}"

password_token() {
  local user="$1"
  local response http_code body
  response=$(curl -sS -w '\n%{http_code}' -X POST "${ISSUER}/protocol/openid-connect/token" \
    -H 'Content-Type: application/x-www-form-urlencoded' \
    -d "grant_type=password&client_id=${CLIENT_ID}&username=${user}&password=${USER_PASSWORD}")
  http_code=$(printf '%s\n' "$response" | tail -1)
  body=$(printf '%s\n' "$response" | sed '$d')
  if [[ "$http_code" != "200" ]]; then
    echo "password grant failed for ${user}: HTTP ${http_code} body=${body}" >&2
    return 1
  fi
  printf '%s\n' "$body" | jq -r .access_token
}

echo "==> Mint tokens"
TOKEN_AUTHOR=$(password_token author-a)
TOKEN_READER=$(password_token reader-a)
TOKEN_TENANT_B=$(password_token author-b)

echo "==> Wrong-audience client (negative AuthN evidence)"
WRONG_CLIENT_ID="newsfeed-wrong-aud"
curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/clients" "${auth_hdr[@]}" \
  -d "{
    \"clientId\": \"${WRONG_CLIENT_ID}\",
    \"enabled\": true,
    \"publicClient\": true,
    \"directAccessGrantsEnabled\": true,
    \"standardFlowEnabled\": true,
    \"protocol\": \"openid-connect\",
    \"fullScopeAllowed\": true
  }" >/dev/null
WRONG_UUID=$(curl -fsS "$KC_BASE/admin/realms/${REALM}/clients?clientId=${WRONG_CLIENT_ID}" \
  -H "Authorization: Bearer ${ADMIN_TOKEN}" | jq -r '.[0].id')
curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/clients/${WRONG_UUID}/protocol-mappers/models" \
  "${auth_hdr[@]}" -d '{
    "name": "audience-other",
    "protocol": "openid-connect",
    "protocolMapper": "oidc-audience-mapper",
    "config": {
      "included.custom.audience": "other-api",
      "access.token.claim": "true",
      "id.token.claim": "true"
    }
  }' >/dev/null
curl -fsS -X POST "$KC_BASE/admin/realms/${REALM}/clients/${WRONG_UUID}/protocol-mappers/models" \
  "${auth_hdr[@]}" -d '{
    "name": "tenant-attr",
    "protocol": "openid-connect",
    "protocolMapper": "oidc-usermodel-attribute-mapper",
    "config": {
      "user.attribute": "tenant",
      "claim.name": "tenant",
      "jsonType.label": "String",
      "id.token.claim": "true",
      "access.token.claim": "true",
      "userinfo.token.claim": "true",
      "aggregate.attrs": "false"
    }
  }' >/dev/null
TOKEN_WRONG_AUD=$(curl -sS -X POST "${ISSUER}/protocol/openid-connect/token" \
  -H 'Content-Type: application/x-www-form-urlencoded' \
  -d "grant_type=password&client_id=${WRONG_CLIENT_ID}&username=author-a&password=${USER_PASSWORD}" \
  | jq -r .access_token)
if [[ -z "$TOKEN_WRONG_AUD" || "$TOKEN_WRONG_AUD" == "null" ]]; then
  echo "failed to mint wrong-audience token" >&2
  exit 1
fi

echo "==> Token claim preview (author-a)"
PAYLOAD=$(printf '%s' "$TOKEN_AUTHOR" | cut -d. -f2 | tr '_-' '/+')
PAD=$(( (4 - ${#PAYLOAD} % 4) % 4 ))
printf '%s%s' "$PAYLOAD" "$(printf '%*s' "$PAD" '' | tr ' ' '=')" \
  | base64 -d 2>/dev/null \
  | jq '{tenant,roles,aud}' \
  || echo "(claim preview unavailable)"

export AXVORA_TEST_POSTGRES_URL="$PG_URL"
export AXVORA_DATABASE_TLS_MODE=disabled
export AXVORA_TEST_OIDC_ISSUER="$ISSUER"
export AXVORA_TEST_OIDC_AUDIENCE="$AUDIENCE"
export AXVORA_TEST_OIDC_CLIENT_ID="$CLIENT_ID"
export AXVORA_TEST_OIDC_TOKEN_AUTHOR="$TOKEN_AUTHOR"
export AXVORA_TEST_OIDC_TOKEN_READER="$TOKEN_READER"
export AXVORA_TEST_OIDC_TOKEN_TENANT_B="$TOKEN_TENANT_B"
export AXVORA_TEST_OIDC_TOKEN_WRONG_AUD="$TOKEN_WRONG_AUD"

echo "==> Running live_trust_chain"
cd "$ROOT"
set +e
cargo test -p example-newsfeed --features postgres,oidc-http \
  --test live_trust_chain -- --ignored --test-threads=1 \
  2>&1 | tee "$SCRATCH/live_trust_chain.log"
EXIT=${PIPESTATUS[0]}
set -e

echo "EXIT=${EXIT}" | tee -a "$SCRATCH/live_trust_chain.log"
echo "log: $SCRATCH/live_trust_chain.log"
exit "$EXIT"
