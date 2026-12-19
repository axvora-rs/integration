#!/usr/bin/env bash
# Update .github/ecosystem-snapshot.json to the current default-branch HEAD of
# every ecosystem repository. The resulting diff is meant to be reviewed and
# merged through a pull request.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
snapshot="${root}/.github/ecosystem-snapshot.json"
tmp="$(mktemp)"
trap 'rm -f "${tmp}"' EXIT

jq -e 'type == "object" and length > 0' "${snapshot}" > /dev/null

{
  printf '{\n'
  first=1
  while IFS= read -r repo; do
    sha="$(git ls-remote "https://github.com/axvora-rs/${repo}.git" HEAD | cut -f1)"
    if [[ ! "${sha}" =~ ^[0-9a-f]{40}$ ]]; then
      echo "failed to resolve HEAD for axvora-rs/${repo}" >&2
      exit 1
    fi
    if [[ "${first}" -eq 0 ]]; then printf ',\n'; fi
    first=0
    printf '  "%s": "%s"' "${repo}" "${sha}"
  done < <(jq -r 'keys_unsorted[]' "${snapshot}")
  printf '\n}\n'
} > "${tmp}"

jq . "${tmp}" > "${snapshot}"
echo "updated ${snapshot}"
