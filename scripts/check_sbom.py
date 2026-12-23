#!/usr/bin/env python3
"""Structurally validate CycloneDX SBOM documents.

The generator (``scripts/generate-sboms.sh``) emits CycloneDX JSON into a
gitignored build directory. This checker confirms each document is a
CycloneDX BOM with a supported spec version and at least one well-formed
component. It is stdlib-only and proves itself with ``--self-test``.

Exit codes:
    0  every SBOM is structurally valid
    1  at least one SBOM is invalid
    2  missing input or CLI usage error

Usage:
    python3 scripts/check_sbom.py target/sbom
    python3 scripts/check_sbom.py path/to/bom.json
    python3 scripts/check_sbom.py --self-test
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from pathlib import Path

SUPPORTED_SPEC_VERSIONS = {"1.3", "1.4", "1.5", "1.6", "1.7"}
MANIFEST_NAMES = {"summary.tsv"}


class InvalidSBOM(Exception):
    """A document is not a structurally valid CycloneDX BOM."""


def validate_document(document: object, where: object) -> int:
    """Validate one parsed CycloneDX document and return its component count."""
    if not isinstance(document, dict):
        raise InvalidSBOM(f"{where}: document is not a JSON object")
    if document.get("bomFormat") != "CycloneDX":
        raise InvalidSBOM(f"{where}: bomFormat is not 'CycloneDX'")
    spec = document.get("specVersion")
    if spec not in SUPPORTED_SPEC_VERSIONS:
        raise InvalidSBOM(f"{where}: unsupported specVersion {spec!r}")
    components = document.get("components")
    if not isinstance(components, list) or not components:
        raise InvalidSBOM(f"{where}: no components")
    for index, component in enumerate(components):
        if not isinstance(component, dict):
            raise InvalidSBOM(f"{where}: component[{index}] is not an object")
        if not component.get("type"):
            raise InvalidSBOM(f"{where}: component[{index}] has no type")
        if not component.get("name"):
            raise InvalidSBOM(f"{where}: component[{index}] has no name")
        purl = component.get("purl")
        if purl is not None and not str(purl).startswith("pkg:"):
            raise InvalidSBOM(f"{where}: component[{index}] has a non-purl reference")
    return len(components)


def iter_sbom_files(path: Path):
    if path.is_file():
        yield path
        return
    for candidate in sorted(path.rglob("*.json")):
        if candidate.name in MANIFEST_NAMES:
            continue
        yield candidate


def validate_path(path: Path) -> tuple[int, int]:
    """Validate every SBOM under *path*; return (files, components)."""
    files = list(iter_sbom_files(path))
    if not files:
        raise InvalidSBOM(f"{path}: no SBOM JSON files found")
    total = 0
    for file in files:
        try:
            document = json.loads(file.read_text())
        except json.JSONDecodeError as error:
            raise InvalidSBOM(f"{file}: invalid JSON: {error}") from error
        count = validate_document(document, file)
        total += count
        print(f"ok {file} ({count} components)")
    return len(files), total


def run_self_test() -> int:
    valid = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "components": [
            {
                "type": "library",
                "name": "serde",
                "version": "1.0.0",
                "purl": "pkg:cargo/serde@1.0.0",
            }
        ],
    }
    cases = [
        ("valid minimal", valid, True),
        ("wrong bomFormat", {**valid, "bomFormat": "SPDX"}, False),
        ("unsupported spec", {**valid, "specVersion": "9.9"}, False),
        ("missing components", {"bomFormat": "CycloneDX", "specVersion": "1.5"}, False),
        ("empty components", {**valid, "components": []}, False),
        (
            "component without name",
            {**valid, "components": [{"type": "library"}]},
            False,
        ),
        ("component without type", {**valid, "components": [{"name": "x"}]}, False),
        (
            "non-purl reference",
            {
                **valid,
                "components": [{"type": "library", "name": "x", "purl": "http://x"}],
            },
            False,
        ),
    ]
    failures = 0
    for label, document, expected in cases:
        try:
            validate_document(document, label)
            passed = True
        except InvalidSBOM:
            passed = False
        if passed != expected:
            print(f"FAIL self-test: {label} (expected valid={expected})")
            failures += 1

    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "bom.json").write_text(json.dumps(valid))
        try:
            files, components = validate_path(root)
        except InvalidSBOM as error:
            print(f"FAIL self-test: valid directory rejected: {error}")
            failures += 1
        else:
            if (files, components) != (1, 1):
                print(
                    f"FAIL self-test: directory counts {(files, components)} != (1, 1)"
                )
                failures += 1

    if failures:
        print(f"SBOM checker self-test: {failures} failure(s)")
        return 1
    print(f"SBOM checker self-test: all {len(cases) + 1} cases passed")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument(
        "path", nargs="?", type=Path, help="SBOM file or directory to validate"
    )
    parser.add_argument(
        "--self-test", action="store_true", help="prove the checker on fixtures"
    )
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()
    if args.path is None:
        parser.error("a path is required (or use --self-test)")
    try:
        files, components = validate_path(args.path)
    except InvalidSBOM as error:
        print(f"invalid SBOM: {error}", file=sys.stderr)
        return 1
    print(f"validated {files} SBOM(s), {components} components total")
    return 0


if __name__ == "__main__":
    sys.exit(main())
