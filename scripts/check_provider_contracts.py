#!/usr/bin/env python3
"""Fail-closed contract coverage for AXVORA provider implementations.

Discovers production ``impl Trait for Type`` blocks for the watched provider
traits across the ecosystem checkouts and requires every one of them to have a
registry entry (``contracts/providers.json``) pointing at a contract test or an
existing suite. A new provider without an entry is an error, so a breaking
change in a provider cannot land unnoticed behind a missing contract.

Only the Python standard library is used.

Usage:
    python3 scripts/check_provider_contracts.py            # check the ecosystem
    python3 scripts/check_provider_contracts.py --list     # show discovery
    python3 scripts/check_provider_contracts.py --self-test
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tempfile
from pathlib import Path

SCHEMA = 1
INTEGRATION_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_ROOT = INTEGRATION_ROOT.parent
DEFAULT_REGISTRY = INTEGRATION_ROOT / "contracts" / "providers.json"

# Language-level blanket impls are not providers of their own; they forward to
# whatever the inner value implements.
BLANKET_TYPES = {"Arc", "Box", "Rc", "Vec", "&", "Cow"}

IMPL_RE = re.compile(
    r"^\s*impl(?:\s*<[^>]*>)?\s+"
    r"(?P<trait>[A-Za-z_][A-Za-z0-9_]*)"
    r"(?:\s*<[^>]*>)?\s+for\s+"
    r"(?P<type>(?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*)"
)
PUB_TYPE_RE = re.compile(
    r"^\s*pub(?:\([^)]*\))?\s+(?:struct|enum|trait|type)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)",
    re.MULTILINE,
)


class ContractError(Exception):
    """A registry or coverage problem, reported without a traceback."""


def _short_type(full: str) -> str:
    return full.rsplit("::", 1)[-1]


def is_test_path(path: Path) -> bool:
    name = path.name
    return (
        "tests" in path.parts
        or name in {"tests.rs", "test.rs"}
        or name.endswith("_tests.rs")
        or name.endswith("_test.rs")
    )


def iter_source_files(root: Path, repositories: list[str]):
    for repo in repositories:
        base = root / repo
        if not base.is_dir():
            raise ContractError(f"configured repository {repo!r} is missing at {base}")
        for path in sorted(base.rglob("*.rs")):
            parts = path.parts
            if "target" in parts or any(part.startswith(".") for part in parts):
                continue
            if is_test_path(path):
                continue
            yield repo, path


def public_type_names(root: Path, repositories: list[str]) -> set[str]:
    """Every type declared ``pub`` anywhere in the scanned repositories."""
    names: set[str] = set()
    for _repo, path in iter_source_files(root, repositories):
        try:
            text = path.read_text(encoding="utf-8", errors="ignore")
        except OSError as error:
            raise ContractError(f"cannot read {path}: {error}") from error
        names.update(match.group("name") for match in PUB_TYPE_RE.finditer(text))
    return names


def discover(root: Path, watched: list[str], repositories: list[str]):
    """Yields ``(trait, type, repo, relative-file)`` for production impls."""
    watched_set = set(watched)
    public = public_type_names(root, repositories)
    found = []
    for repo, path in iter_source_files(root, repositories):
        text = path.read_text(encoding="utf-8", errors="ignore")
        for number, line in enumerate(text.splitlines(), 1):
            match = IMPL_RE.match(line)
            if not match:
                continue
            trait = match.group("trait")
            if trait not in watched_set:
                continue
            provider = _short_type(match.group("type"))
            if provider in BLANKET_TYPES:
                continue
            # Private types are test doubles or internal helpers. Public types
            # are part of the composition surface and must be registered.
            if provider not in public:
                continue
            relative = path.relative_to(root / repo)
            found.append((trait, provider, repo, f"{relative}:{number}"))
    return found


def load_registry(path: Path) -> dict:
    try:
        registry = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as error:
        raise ContractError(f"registry not found: {path}") from error
    except json.JSONDecodeError as error:
        raise ContractError(f"registry is not valid JSON: {error}") from error

    if registry.get("schema") != SCHEMA:
        raise ContractError(f"registry schema must be {SCHEMA}")
    for key in ("watched_traits", "repositories", "providers"):
        if key not in registry:
            raise ContractError(f"registry is missing {key!r}")
    if not registry["watched_traits"] or len(set(registry["watched_traits"])) != len(
        registry["watched_traits"]
    ):
        raise ContractError("watched_traits must be non-empty and unique")

    seen = {}
    for entry in registry["providers"]:
        for key in ("trait", "type", "contract"):
            if key not in entry:
                raise ContractError(f"provider entry is missing {key!r}: {entry}")
        identity = (entry["trait"], entry["type"])
        if identity in seen:
            raise ContractError(
                f"duplicate provider entry {identity[0]}:{identity[1]} in the registry"
            )
        seen[identity] = entry
    return registry


def validate_contract(root: Path, registry: dict, entry: dict) -> None:
    contract = entry["contract"]
    kind = contract.get("kind")
    label = f"{entry['trait']}:{entry['type']}"
    if kind == "blanket":
        inherits = contract.get("inherits")
        identities = {
            (candidate["trait"], candidate["type"])
            for candidate in registry["providers"]
        }
        if inherits != "*" and tuple(inherits.split(":", 1)) not in identities:
            raise ContractError(
                f"{label}: blanket inherits unknown provider {inherits!r}"
            )
        return
    if kind not in {"rust-test", "suite"}:
        raise ContractError(f"{label}: unknown contract kind {kind!r}")

    repo = contract.get("repo")
    relative = contract.get("path")
    if not repo or not relative:
        raise ContractError(f"{label}: contract needs repo and path")
    source = root / repo / relative
    if not source.is_file():
        raise ContractError(f"{label}: contract file does not exist: {source}")
    text = source.read_text(encoding="utf-8", errors="ignore")
    test = contract.get("test")
    if test:
        if not re.search(rf"\bfn\s+{re.escape(test)}\s*\(", text):
            raise ContractError(f"{label}: {source} has no test function {test!r}")
    elif kind == "rust-test":
        raise ContractError(f"{label}: rust-test contract needs a test name")
    else:
        if not re.search(r"#\[(tokio::)?test", text) and "#[ignore" not in text:
            raise ContractError(f"{label}: suite {source} contains no test")


def check(root: Path, registry_path: Path, verbose: bool = False) -> list[str]:
    registry = load_registry(registry_path)
    registered = {
        (entry["trait"], entry["type"]): entry for entry in registry["providers"]
    }

    for entry in registry["providers"]:
        validate_contract(root, registry, entry)

    discovered = discover(root, registry["watched_traits"], registry["repositories"])
    missing = []
    for trait, provider, repo, location in discovered:
        if (trait, provider) not in registered:
            missing.append(f"{trait}:{provider} implemented at {repo}/{location}")
    if missing:
        raise ContractError(
            "providers without a contract entry (add one to contracts/providers.json):\n  "
            + "\n  ".join(missing)
        )

    if verbose:
        for trait, provider, _repo, location in discovered:
            contract = registered[(trait, provider)]["contract"]
            target = (
                contract.get("test") or contract.get("path") or contract.get("inherits")
            )
            print(f"  {trait}:{provider} -> {contract['kind']} {target} ({location})")
    return sorted({trait for trait, *_ in discovered})


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def self_test() -> None:
    """Proves the checker fails closed and accepts a fully mapped tree."""
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        registry_path = root / "providers.json"
        repo = root / "sample"
        _write(repo / "crates" / "demo" / "src" / "provider.rs", "")
        provider = repo / "crates" / "demo" / "src" / "provider.rs"
        suite = repo / "crates" / "demo" / "tests" / "contract.rs"

        provider.write_text(
            "pub struct GoodProvider;\n"
            "impl DatabaseProvider for GoodProvider {}\n"
            "pub struct NewProvider;\n"
            "impl DatabaseProvider for NewProvider {}\n"
            "struct TestDouble;\n"
            "impl DatabaseProvider for TestDouble {}\n",
            encoding="utf-8",
        )
        _write(suite, "#[test]\nfn good_provider_contract() {}\n")

        def registry(providers):
            return {
                "schema": SCHEMA,
                "watched_traits": ["DatabaseProvider"],
                "repositories": ["sample"],
                "providers": providers,
            }

        good = {
            "trait": "DatabaseProvider",
            "type": "GoodProvider",
            "contract": {
                "kind": "rust-test",
                "repo": "sample",
                "path": "crates/demo/tests/contract.rs",
                "test": "good_provider_contract",
            },
        }

        def expect_failure(providers, needle: str, label: str) -> None:
            registry_path.write_text(json.dumps(registry(providers)), encoding="utf-8")
            try:
                check(root, registry_path)
            except ContractError as error:
                if needle not in str(error):
                    raise SystemExit(
                        f"self-test {label}: failure mentioned {error!s}, wanted {needle!r}"
                    )
                return
            raise SystemExit(f"self-test {label}: expected a failure, got success")

        # A discovered provider with no entry must fail.
        expect_failure([good], "NewProvider", "unmapped provider")

        # Mapping it makes the tree pass; the private test double is ignored.
        mapped = dict(good, type="NewProvider")
        registry_path.write_text(json.dumps(registry([good, mapped])), encoding="utf-8")
        check(root, registry_path)

        # A contract pointing at a missing test must fail.
        broken = {
            "trait": "DatabaseProvider",
            "type": "GoodProvider",
            "contract": dict(good["contract"], test="does_not_exist"),
        }
        expect_failure([broken, mapped], "does_not_exist", "missing test")

        # A duplicated provider entry must fail.
        expect_failure([good, good], "duplicate provider", "duplicate entry")

        # A blanket entry inheriting an unknown provider must fail.
        blanket = {
            "trait": "DatabaseProvider",
            "type": "Wrapper",
            "contract": {"kind": "blanket", "inherits": "DatabaseProvider:Unknown"},
        }
        expect_failure([good, mapped, blanket], "inherits unknown", "blanket inherits")

    print("self-test: OK (fails closed on an unmapped provider, a missing test,")
    print("           a duplicate entry and an unknown blanket inheritance)")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--root", type=Path, default=DEFAULT_ROOT)
    parser.add_argument("--registry", type=Path, default=DEFAULT_REGISTRY)
    parser.add_argument("--list", action="store_true", help="list discovered providers")
    parser.add_argument("--verbose", action="store_true")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)

    if args.self_test:
        self_test()
        return 0

    try:
        if args.list:
            registry = load_registry(args.registry)
            registered = {
                (entry["trait"], entry["type"]) for entry in registry["providers"]
            }
            for trait, provider, repo, location in discover(
                args.root, registry["watched_traits"], registry["repositories"]
            ):
                state = "registered" if (trait, provider) in registered else "MISSING"
                print(f"{state:10} {trait}:{provider} ({repo}/{location})")
            return 0
        traits = check(args.root, args.registry, verbose=args.verbose)
    except ContractError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(
        f"provider contracts: OK ({len(traits)} trait families covered: {', '.join(traits)})"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
