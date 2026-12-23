#!/usr/bin/env bash
# Generate a CycloneDX SBOM for every AXVORA repository and prove the
# generation left each Cargo.lock byte-identical (V-SC-04).
#
# Each repository is treated as its own workspace: cargo-cyclonedx runs inside
# it, one bom.json per workspace member. Generated files are moved into a
# gitignored build directory; the source trees are left clean.
#
# The script continues past a failing repository so the report covers all of
# them, restores any rewritten Cargo.lock from a snapshot, and exits non-zero
# if any lockfile changed or any generation failed.
#
# Usage:
#   bash scripts/generate-sboms.sh
#   bash scripts/generate-sboms.sh --root .. --out target/sbom --repos "ai crypto"
#
# In the coordinator checkout repositories live at <root>/<repo>; in CI they
# live at <root>/.ecosystem/<repo> (integration itself stays at <root>/integration).

set -euo pipefail

ALL_REPOS="axvora foundation runtime data ai crypto identity messaging storage enterprise harness integration"

script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
root="$(cd "${script_dir}/../.." && pwd)"
out=""
repos="$ALL_REPOS"

usage() {
    sed -n '2,20p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --root) root="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --repos) repos="$2"; shift 2 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done

root="$(cd "$root" && pwd)"
if [[ -z "$out" ]]; then out="${root}/integration/target/sbom"; fi
mkdir -p "$out"

state_dir="$(mktemp -d "${TMPDIR:-/tmp}/axvora-sbom.XXXXXX")"
current_lock=""
current_backup=""

cleanup() {
    if [[ -n "$current_lock" && -f "$current_backup" ]]; then
        if [[ "$(hash_file "$current_lock")" != "$(hash_file "$current_backup")" ]]; then
            cp "$current_backup" "$current_lock"
        fi
    fi
    rm -rf "$state_dir"
}
trap cleanup EXIT

hash_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    else
        shasum -a 256 "$1" | awk '{print $1}'
    fi
}

locate_repo() {
    local name="$1"
    local candidate
    for candidate in "${root}/${name}" "${root}/.ecosystem/${name}"; do
        if [[ -f "${candidate}/Cargo.toml" ]]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    return 1
}

summary="${out}/summary.tsv"
printf 'repo\tsboms\tlock_before\tlock_observed\tlock_status\trc\n' > "$summary"

failed_repos=""
total_sboms=0
repo_count=0

for repo in $repos; do
    if ! repo_dir="$(locate_repo "$repo")"; then
        printf '%-12s MISSING (no Cargo.toml under %s)\n' "$repo" "$root"
        failed_repos="${failed_repos} ${repo}"
        continue
    fi
    if [[ ! -f "${repo_dir}/Cargo.lock" ]]; then
        printf '%-12s SKIP (no Cargo.lock)\n' "$repo"
        continue
    fi
    repo_count=$((repo_count + 1))

    lock="${repo_dir}/Cargo.lock"
    current_lock="$lock"
    current_backup="${state_dir}/${repo}.lock"
    cp "$lock" "$current_backup"
    before="$(hash_file "$lock")"

    existing="${state_dir}/${repo}.existing"
    find "$repo_dir" -name 'bom.json' -not -path '*/target/*' -print0 > "$existing" 2>/dev/null || true

    log="${state_dir}/${repo}.log"
    if ( cd "$repo_dir" && cargo cyclonedx --all --all-features --target all \
            --format json --spec-version 1.5 --override-filename bom ) > "$log" 2>&1; then
        rc=0
    else
        rc=$?
    fi

    observed="$(hash_file "$lock")"
    if [[ "$before" == "$observed" ]]; then
        lock_status="unchanged"
    else
        cp "$current_backup" "$lock"
        lock_status="CHANGED(restored)"
        failed_repos="${failed_repos} ${repo}"
    fi
    current_lock=""
    current_backup=""

    dest="${out}/${repo}"
    count=0
    while IFS= read -r -d '' bom; do
        if grep -qxF "$bom" "$existing"; then
            continue
        fi
        relative="${bom#"${repo_dir}/"}"
        mkdir -p "${dest}/$(dirname "$relative")"
        mv "$bom" "${dest}/${relative}"
        count=$((count + 1))
    done < <(find "$repo_dir" -name 'bom.json' -not -path '*/target/*' -print0 2>/dev/null)

    total_sboms=$((total_sboms + count))
    if [[ "$rc" -ne 0 ]]; then
        failed_repos="${failed_repos} ${repo}"
        tail -n 3 "$log" | sed 's/^/    /' >&2
    fi
    printf '%-12s rc=%s sboms=%-2s lock=%s %s -> %s\n' \
        "$repo" "$rc" "$count" "$lock_status" "$before" "$observed"
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' \
        "$repo" "$count" "$before" "$observed" "$lock_status" "$rc" >> "$summary"
done

printf '\nGenerated %s SBOM(s) for %s repositor%s into %s\n' \
    "$total_sboms" "$repo_count" "$([[ "$repo_count" -eq 1 ]] && echo y || echo ies)" "$out"

if [[ -n "$failed_repos" ]]; then
    printf 'FAILED:%s\n' "$failed_repos" >&2
    exit 1
fi
