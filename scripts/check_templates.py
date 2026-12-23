#!/usr/bin/env python3
"""Verify the scaffold templates embedded in the AXVORA CLI are versioned.

The CLI renders project, service and resource scaffolds from Rust string
literals compiled into ``axvora-cli``. Those literals are not independently
versioned, so this checker keeps a canonical, checksummed copy of each one
under ``templates/`` (see ``templates/manifest.json``) and fails when the
embedded literal drifts from that copy.

The checker is stdlib-only and never executes the CLI: it extracts each
literal from the CLI source at the recorded anchor, decodes it exactly like
Rust would, and compares it byte-for-byte with the versioned file and the
manifest checksum.

Exit codes:
    0  every versioned template matches its embedded source
    1  at least one template drifted, is missing, or is orphaned
    2  missing, malformed or ambiguous input (manifest, CLI source, usage)

Usage:
    python3 scripts/check_templates.py
    python3 scripts/check_templates.py --cli-root ../axvora/apps/cli
    python3 scripts/check_templates.py --update
    python3 scripts/check_templates.py --self-test
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_CLI_ROOT = REPO_ROOT.parent / "axvora" / "apps" / "cli"
DEFAULT_TEMPLATES = REPO_ROOT / "templates"
DEFAULT_MANIFEST = DEFAULT_TEMPLATES / "manifest.json"
SCHEMA_VERSION = 1
VERSION_RE = re.compile(r"^\d+\.\d+\.\d+$")


class InputError(Exception):
    """Missing, malformed or ambiguous input."""


class ExtractError(Exception):
    """The embedded template literal cannot be located or decoded."""


def parse_rust_literal(text: str, pos: int) -> tuple[str, int]:
    """Decode one Rust string literal starting at (or after whitespace from) pos."""
    length = len(text)
    while pos < length and text[pos].isspace():
        pos += 1
    if pos >= length:
        raise ExtractError("expected a string literal, found end of file")

    raw = re.match(r'r(#*)"', text[pos:])
    if raw:
        hashes = raw.group(1)
        start = pos + raw.end()
        terminator = '"' + hashes
        end = text.find(terminator, start)
        if end < 0:
            raise ExtractError("unterminated raw string literal")
        return text[start:end], end + len(terminator)

    if text[pos] != '"':
        raise ExtractError(f"expected a string literal, found {text[pos]!r}")

    out: list[str] = []
    index = pos + 1
    simple = {
        "n": "\n",
        "t": "\t",
        "r": "\r",
        "0": "\0",
        "\\": "\\",
        '"': '"',
        "'": "'",
    }
    while index < length:
        char = text[index]
        if char == '"':
            return "".join(out), index + 1
        if char != "\\":
            out.append(char)
            index += 1
            continue
        index += 1
        if index >= length:
            raise ExtractError("unterminated escape sequence")
        escape = text[index]
        if escape in simple:
            out.append(simple[escape])
            index += 1
        elif escape == "x":
            digits = text[index + 1 : index + 3]
            if len(digits) != 2 or any(
                digit not in "0123456789abcdefABCDEF" for digit in digits
            ):
                raise ExtractError("invalid \\x escape")
            out.append(chr(int(digits, 16)))
            index += 3
        elif escape == "u":
            unicode_escape = re.match(r"u\{([0-9a-fA-F_]+)\}", text[index:])
            if not unicode_escape:
                raise ExtractError("invalid \\u escape")
            out.append(chr(int(unicode_escape.group(1).replace("_", ""), 16)))
            index += unicode_escape.end()
        elif escape == "\n":
            index += 1
            while index < length and text[index] in " \t\n\r":
                index += 1
        else:
            raise ExtractError(f"unsupported escape sequence \\{escape}")
    raise ExtractError("unterminated string literal")


def extract_template(source: str, anchor: str) -> str:
    """Return the literal that follows a unique anchor, unwrapping format!()."""
    index = source.find(anchor)
    if index < 0:
        raise ExtractError(f"anchor not found: {anchor!r}")
    if source.find(anchor, index + 1) >= 0:
        raise ExtractError(f"anchor is not unique: {anchor!r}")
    pos = index + len(anchor)
    while pos < len(source) and source[pos].isspace():
        pos += 1
    if source.startswith("format!", pos):
        pos += len("format!")
        while pos < len(source) and source[pos].isspace():
            pos += 1
        if pos >= len(source) or source[pos] != "(":
            raise ExtractError("format! is not followed by an argument list")
        pos += 1
    content, _ = parse_rust_literal(source, pos)
    return content


def digest(content: str) -> str:
    return hashlib.sha256(content.encode("utf-8")).hexdigest()


def load_manifest(path: Path) -> dict:
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as error:
        raise InputError(f"{path}: {error}") from error
    try:
        manifest = json.loads(raw)
    except json.JSONDecodeError as error:
        raise InputError(f"{path}: invalid JSON: {error}") from error
    if not isinstance(manifest, dict):
        raise InputError(f"{path}: manifest must be a JSON object")
    if manifest.get("schema") != SCHEMA_VERSION:
        raise InputError(f"{path}: unsupported schema {manifest.get('schema')!r}")
    if not VERSION_RE.match(str(manifest.get("template_set_version", ""))):
        raise InputError(f"{path}: template_set_version must be MAJOR.MINOR.PATCH")
    entries = manifest.get("templates")
    if not isinstance(entries, list) or not entries:
        raise InputError(f"{path}: templates must be a non-empty list")
    seen: set[str] = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise InputError(f"{path}: every template entry must be an object")
        template_id = entry.get("id")
        if not isinstance(template_id, str) or not template_id:
            raise InputError(f"{path}: template id must be a non-empty string")
        if template_id in seen:
            raise InputError(f"{path}: duplicate template id {template_id!r}")
        seen.add(template_id)
        if not VERSION_RE.match(str(entry.get("version", ""))):
            raise InputError(
                f"{path}: {template_id}: version must be MAJOR.MINOR.PATCH"
            )
        if not isinstance(entry.get("path"), str) or not entry["path"]:
            raise InputError(f"{path}: {template_id}: path must be a non-empty string")
        source = entry.get("source")
        if (
            not isinstance(source, dict)
            or not isinstance(source.get("file"), str)
            or not isinstance(source.get("anchor"), str)
            or not source["file"]
            or not source["anchor"]
        ):
            raise InputError(
                f"{path}: {template_id}: source.file and source.anchor are required"
            )
    return manifest


def verify(cli_root: Path, templates_dir: Path, manifest_path: Path) -> list[str]:
    """Return a list of drift/consistency problems; empty means everything matches."""
    manifest = load_manifest(manifest_path)
    problems: list[str] = []
    sources: dict[Path, str] = {}
    expected_files: set[Path] = set()

    for entry in manifest["templates"]:
        template_id = entry["id"]
        source_path = cli_root / entry["source"]["file"]
        if source_path not in sources:
            try:
                sources[source_path] = source_path.read_text(encoding="utf-8")
            except OSError as error:
                problems.append(
                    f"{template_id}: cannot read CLI source {source_path}: {error}"
                )
                sources[source_path] = ""
        try:
            embedded = extract_template(sources[source_path], entry["source"]["anchor"])
        except ExtractError as error:
            problems.append(f"{template_id}: {source_path}: {error}")
            continue

        canonical_path = templates_dir / entry["path"]
        expected_files.add(canonical_path.resolve())
        embedded_digest = digest(embedded)
        try:
            canonical = canonical_path.read_text(encoding="utf-8")
        except OSError as error:
            problems.append(
                f"{template_id}: cannot read versioned template {canonical_path}: {error}"
            )
            canonical = None
        if canonical is not None and canonical != embedded:
            problems.append(
                f"{template_id}: embedded CLI template drifted from {canonical_path} "
                f"(embedded sha256 {embedded_digest[:12]}, versioned sha256 {digest(canonical)[:12]})"
            )
        if entry.get("sha256") != embedded_digest:
            problems.append(
                f"{template_id}: manifest sha256 {str(entry.get('sha256'))[:12]} does not match "
                f"embedded template {embedded_digest[:12]}"
            )
        if entry.get("bytes") != len(embedded.encode("utf-8")):
            problems.append(f"{template_id}: manifest byte count is stale")

    for path in sorted(templates_dir.rglob("*.tpl")):
        if path.resolve() not in expected_files:
            problems.append(
                f"{path}: versioned template is not listed in {manifest_path.name}"
            )
    return problems


def update(cli_root: Path, templates_dir: Path, manifest_path: Path) -> list[str]:
    """Refresh versioned copies and checksums, bumping the patch version on change."""
    manifest = load_manifest(manifest_path)
    changed: list[str] = []
    for entry in manifest["templates"]:
        source_path = cli_root / entry["source"]["file"]
        try:
            source = source_path.read_text(encoding="utf-8")
        except OSError as error:
            raise InputError(
                f"{entry['id']}: cannot read CLI source {source_path}: {error}"
            ) from error
        try:
            embedded = extract_template(source, entry["source"]["anchor"])
        except ExtractError as error:
            raise InputError(f"{entry['id']}: {source_path}: {error}") from error

        canonical_path = templates_dir / entry["path"]
        previous = (
            canonical_path.read_text(encoding="utf-8")
            if canonical_path.is_file()
            else None
        )
        if previous != embedded:
            canonical_path.parent.mkdir(parents=True, exist_ok=True)
            canonical_path.write_text(embedded, encoding="utf-8")
            if previous is not None and entry.get("sha256"):
                major, minor, patch = entry["version"].split(".")
                entry["version"] = f"{major}.{minor}.{int(patch) + 1}"
            changed.append(f"{entry['id']} {entry['version']}")
        entry["sha256"] = digest(embedded)
        entry["bytes"] = len(embedded.encode("utf-8"))

    set_version = manifest["template_set_version"].split(".")
    if changed:
        set_version[2] = str(int(set_version[2]) + 1)
    manifest["template_set_version"] = ".".join(set_version)
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return changed


def self_test() -> None:
    """Prove the checker accepts matches and rejects drift, missing anchors and bad input."""
    with tempfile.TemporaryDirectory(prefix="axvora-templates-") as temporary:
        root = Path(temporary)
        cli_root = root / "cli"
        source = cli_root / "src" / "project.rs"
        source.parent.mkdir(parents=True)
        source.write_text(
            'const RAW: &str = r#"raw @NAME@\n"#;\n'
            'let rendered = format!(\n        "rendered {name}\\n"\n    );\n',
            encoding="utf-8",
        )
        templates = root / "templates"
        (templates / "cli" / "project").mkdir(parents=True)
        (templates / "cli" / "project" / "raw.tpl").write_text(
            "raw @NAME@\n", encoding="utf-8"
        )
        (templates / "cli" / "project" / "rendered.tpl").write_text(
            "rendered {name}\n", encoding="utf-8"
        )
        manifest_path = templates / "manifest.json"

        def write_manifest(
            raw: str = "raw @NAME@\n", rendered: str = "rendered {name}\n"
        ) -> None:
            manifest_path.write_text(
                json.dumps(
                    {
                        "schema": SCHEMA_VERSION,
                        "template_set_version": "1.0.0",
                        "templates": [
                            {
                                "id": "cli/project/raw",
                                "version": "1.0.0",
                                "path": "cli/project/raw.tpl",
                                "source": {
                                    "file": "src/project.rs",
                                    "anchor": "const RAW: &str =",
                                },
                                "sha256": digest(raw),
                                "bytes": len(raw.encode()),
                            },
                            {
                                "id": "cli/project/rendered",
                                "version": "1.0.0",
                                "path": "cli/project/rendered.tpl",
                                "source": {
                                    "file": "src/project.rs",
                                    "anchor": "let rendered =",
                                },
                                "sha256": digest(rendered),
                                "bytes": len(rendered.encode()),
                            },
                        ],
                    }
                ),
                encoding="utf-8",
            )

        cases = 0
        write_manifest()
        if verify(cli_root, templates, manifest_path):
            raise SystemExit("self-test: a matching fixture was reported as drift")
        cases += 1

        original = source.read_text(encoding="utf-8")
        source.write_text(
            original.replace("rendered {name}", "rendered {title}"), encoding="utf-8"
        )
        problems = verify(cli_root, templates, manifest_path)
        if not any(
            "rendered" in problem and "drifted" in problem for problem in problems
        ):
            raise SystemExit(f"self-test: embedded drift was not detected: {problems}")
        cases += 1
        source.write_text(original, encoding="utf-8")

        (templates / "cli" / "project" / "raw.tpl").write_text(
            "raw @OTHER@\n", encoding="utf-8"
        )
        problems = verify(cli_root, templates, manifest_path)
        if not any("raw" in problem and "drifted" in problem for problem in problems):
            raise SystemExit(f"self-test: versioned drift was not detected: {problems}")
        cases += 1
        (templates / "cli" / "project" / "raw.tpl").write_text(
            "raw @NAME@\n", encoding="utf-8"
        )

        source.write_text(
            original.replace("const RAW: &str =", "const RAW_OTHER: &str ="),
            encoding="utf-8",
        )
        problems = verify(cli_root, templates, manifest_path)
        if not any(
            "raw" in problem and "anchor not found" in problem for problem in problems
        ):
            raise SystemExit(
                f"self-test: a missing anchor was not detected: {problems}"
            )
        cases += 1
        source.write_text(original, encoding="utf-8")

        manifest_path.write_text("{ not json", encoding="utf-8")
        try:
            verify(cli_root, templates, manifest_path)
        except InputError:
            cases += 1
        else:
            raise SystemExit("self-test: malformed manifest was accepted")

        write_manifest()
        source.write_text(
            original.replace("rendered {name}", "rendered {title}"), encoding="utf-8"
        )
        changed = update(cli_root, templates, manifest_path)
        if changed != ["cli/project/rendered 1.0.1"]:
            raise SystemExit(
                f"self-test: update did not bump the patch version: {changed}"
            )
        if not verify(cli_root, templates, manifest_path):
            cases += 1
        else:
            raise SystemExit("self-test: update left drift behind")

    print(f"self-test: ok ({cases} cases)")


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--cli-root", type=Path, default=DEFAULT_CLI_ROOT)
    parser.add_argument("--templates", type=Path, default=DEFAULT_TEMPLATES)
    parser.add_argument("--manifest", type=Path, default=DEFAULT_MANIFEST)
    parser.add_argument(
        "--update", action="store_true", help="refresh versioned copies and checksums"
    )
    parser.add_argument(
        "--self-test", action="store_true", help="prove the checker with fixtures"
    )
    arguments = parser.parse_args(argv)

    if arguments.self_test:
        self_test()
        return 0
    if not arguments.cli_root.is_dir():
        print(f"error: CLI source not found: {arguments.cli_root}", file=sys.stderr)
        return 2
    try:
        if arguments.update:
            changed = update(
                arguments.cli_root, arguments.templates, arguments.manifest
            )
            for entry in changed:
                print(f"updated {entry}")
            if not changed:
                print("templates up to date")
            return 0
        problems = verify(arguments.cli_root, arguments.templates, arguments.manifest)
    except InputError as error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    if problems:
        for problem in problems:
            print(f"drift: {problem}", file=sys.stderr)
        print(
            "error: embedded CLI templates drifted; review the change and run --update",
            file=sys.stderr,
        )
        return 1
    manifest = load_manifest(arguments.manifest)
    print(
        f"templates: ok ({len(manifest['templates'])} templates, "
        f"set {manifest['template_set_version']})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
