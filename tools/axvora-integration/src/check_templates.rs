//! Verify scaffold templates embedded in the AXVORA CLI are versioned.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tempfile::tempdir;

use crate::exit_code::ToolResult;

const SCHEMA_VERSION: u64 = 1;

#[derive(Debug)]
struct InputError(String);
#[derive(Debug)]
struct ExtractError(String);

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::fmt::Display for ExtractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn parse_rust_literal(text: &str, mut pos: usize) -> Result<(String, usize), ExtractError> {
    let bytes = text.as_bytes();
    let length = bytes.len();
    while pos < length && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if pos >= length {
        return Err(ExtractError(
            "expected a string literal, found end of file".into(),
        ));
    }

    let rest = &text[pos..];
    if let Some(caps) = Regex::new(r#"^r(#*)""#).expect("regex").captures(rest) {
        let hashes = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let start = pos + caps.get(0).map(|m| m.end()).unwrap_or(0);
        let terminator = format!("\"{hashes}");
        let end = text[start..]
            .find(&terminator)
            .ok_or_else(|| ExtractError("unterminated raw string literal".into()))?;
        return Ok((
            text[start..start + end].to_string(),
            start + end + terminator.len(),
        ));
    }

    if bytes[pos] != b'"' {
        return Err(ExtractError(format!(
            "expected a string literal, found {:?}",
            text[pos..].chars().next().unwrap_or('\0')
        )));
    }

    let mut out = String::new();
    let mut index = pos + 1;
    let simple = [
        ('n', '\n'),
        ('t', '\t'),
        ('r', '\r'),
        ('0', '\0'),
        ('\\', '\\'),
        ('"', '"'),
        ('\'', '\''),
    ];
    let unicode_escape = Regex::new(r"^u\{([0-9a-fA-F_]+)\}").expect("regex");
    while index < length {
        let char = text[index..].chars().next().unwrap();
        let char_len = char.len_utf8();
        if char == '"' {
            return Ok((out, index + 1));
        }
        if char != '\\' {
            out.push(char);
            index += char_len;
            continue;
        }
        index += 1;
        if index >= length {
            return Err(ExtractError("unterminated escape sequence".into()));
        }
        let escape = text[index..].chars().next().unwrap();
        if let Some((_, replacement)) = simple.iter().find(|(k, _)| *k == escape) {
            out.push(*replacement);
            index += escape.len_utf8();
        } else if escape == 'x' {
            let digits = text.get(index + 1..index + 3).unwrap_or("");
            if digits.len() != 2 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(ExtractError("invalid \\x escape".into()));
            }
            let value = u8::from_str_radix(digits, 16).unwrap_or(0);
            out.push(char::from(value));
            index += 3;
        } else if escape == 'u' {
            let rest = &text[index..];
            let Some(caps) = unicode_escape.captures(rest) else {
                return Err(ExtractError("invalid \\u escape".into()));
            };
            let digits = caps
                .get(1)
                .map(|m| m.as_str())
                .unwrap_or("")
                .replace('_', "");
            let value = u32::from_str_radix(&digits, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| ExtractError("invalid \\u escape".into()))?;
            out.push(value);
            index += caps.get(0).map(|m| m.end()).unwrap_or(0);
        } else if escape == '\n' {
            index += 1;
            while index < length && matches!(bytes[index], b' ' | b'\t' | b'\n' | b'\r') {
                index += 1;
            }
        } else {
            return Err(ExtractError(format!(
                "unsupported escape sequence \\{escape}"
            )));
        }
    }
    Err(ExtractError("unterminated string literal".into()))
}

fn extract_template(source: &str, anchor: &str) -> Result<String, ExtractError> {
    let index = source
        .find(anchor)
        .ok_or_else(|| ExtractError(format!("anchor not found: {anchor:?}")))?;
    if source[index + anchor.len()..].contains(anchor) {
        return Err(ExtractError(format!("anchor is not unique: {anchor:?}")));
    }
    let mut pos = index + anchor.len();
    let bytes = source.as_bytes();
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    if source[pos..].starts_with("format!") {
        pos += "format!".len();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() || bytes[pos] != b'(' {
            return Err(ExtractError(
                "format! is not followed by an argument list".into(),
            ));
        }
        pos += 1;
    }
    let (content, _) = parse_rust_literal(source, pos)?;
    Ok(content)
}

fn digest(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn version_ok(value: &str) -> bool {
    Regex::new(r"^\d+\.\d+\.\d+$")
        .expect("regex")
        .is_match(value)
}

fn load_manifest(path: &Path) -> Result<Value, InputError> {
    let raw =
        fs::read_to_string(path).map_err(|e| InputError(format!("{}: {e}", path.display())))?;
    let manifest: Value = serde_json::from_str(&raw)
        .map_err(|e| InputError(format!("{}: invalid JSON: {e}", path.display())))?;
    let object = manifest.as_object().ok_or_else(|| {
        InputError(format!(
            "{}: manifest must be a JSON object",
            path.display()
        ))
    })?;
    if object.get("schema").and_then(Value::as_u64) != Some(SCHEMA_VERSION) {
        return Err(InputError(format!(
            "{}: unsupported schema {:?}",
            path.display(),
            object.get("schema")
        )));
    }
    let set_version = object
        .get("template_set_version")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !version_ok(set_version) {
        return Err(InputError(format!(
            "{}: template_set_version must be MAJOR.MINOR.PATCH",
            path.display()
        )));
    }
    let entries = object
        .get("templates")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            InputError(format!(
                "{}: templates must be a non-empty list",
                path.display()
            ))
        })?;
    if entries.is_empty() {
        return Err(InputError(format!(
            "{}: templates must be a non-empty list",
            path.display()
        )));
    }
    let mut seen = BTreeSet::new();
    for entry in entries {
        let entry = entry.as_object().ok_or_else(|| {
            InputError(format!(
                "{}: every template entry must be an object",
                path.display()
            ))
        })?;
        let template_id = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                InputError(format!(
                    "{}: template id must be a non-empty string",
                    path.display()
                ))
            })?;
        if !seen.insert(template_id.to_string()) {
            return Err(InputError(format!(
                "{}: duplicate template id {template_id:?}",
                path.display()
            )));
        }
        let version = entry.get("version").and_then(Value::as_str).unwrap_or("");
        if !version_ok(version) {
            return Err(InputError(format!(
                "{}: {template_id}: version must be MAJOR.MINOR.PATCH",
                path.display()
            )));
        }
        if entry
            .get("path")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err(InputError(format!(
                "{}: {template_id}: path must be a non-empty string",
                path.display()
            )));
        }
        let source = entry.get("source").and_then(Value::as_object);
        let ok = source.is_some_and(|s| {
            s.get("file")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .is_some()
                && s.get("anchor")
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                    .is_some()
        });
        if !ok {
            return Err(InputError(format!(
                "{}: {template_id}: source.file and source.anchor are required",
                path.display()
            )));
        }
    }
    Ok(manifest)
}

fn verify(
    cli_root: &Path,
    templates_dir: &Path,
    manifest_path: &Path,
) -> Result<Vec<String>, InputError> {
    let manifest = load_manifest(manifest_path)?;
    let mut problems = Vec::new();
    let mut sources: BTreeMapCache = BTreeMapCache::default();
    let mut expected_files = BTreeSet::new();

    for entry in manifest["templates"].as_array().into_iter().flatten() {
        let template_id = entry["id"].as_str().unwrap_or("");
        let source_file = entry["source"]["file"].as_str().unwrap_or("");
        let source_path = cli_root.join(source_file);
        if !sources.contains(&source_path) {
            match fs::read_to_string(&source_path) {
                Ok(text) => sources.insert(source_path.clone(), text),
                Err(error) => {
                    problems.push(format!(
                        "{template_id}: cannot read CLI source {}: {error}",
                        source_path.display()
                    ));
                    sources.insert(source_path.clone(), String::new());
                }
            }
        }
        let embedded = match extract_template(
            sources.get(&source_path),
            entry["source"]["anchor"].as_str().unwrap_or(""),
        ) {
            Ok(text) => text,
            Err(error) => {
                problems.push(format!("{template_id}: {}: {error}", source_path.display()));
                continue;
            }
        };
        let canonical_path = templates_dir.join(entry["path"].as_str().unwrap_or(""));
        if let Ok(resolved) = canonical_path.canonicalize() {
            expected_files.insert(resolved);
        } else {
            expected_files.insert(canonical_path.clone());
        }
        let embedded_digest = digest(&embedded);
        match fs::read_to_string(&canonical_path) {
            Ok(canonical) => {
                if canonical != embedded {
                    problems.push(format!(
                        "{template_id}: embedded CLI template drifted from {} \
                         (embedded sha256 {}, versioned sha256 {})",
                        canonical_path.display(),
                        &embedded_digest[..12],
                        &digest(&canonical)[..12]
                    ));
                }
            }
            Err(error) => problems.push(format!(
                "{template_id}: cannot read versioned template {}: {error}",
                canonical_path.display()
            )),
        }
        let manifest_sha = entry.get("sha256").and_then(Value::as_str).unwrap_or("");
        if manifest_sha != embedded_digest {
            problems.push(format!(
                "{template_id}: manifest sha256 {} does not match embedded template {}",
                &manifest_sha[..manifest_sha.len().min(12)],
                &embedded_digest[..12]
            ));
        }
        let bytes = embedded.as_bytes().len() as u64;
        if entry.get("bytes").and_then(Value::as_u64) != Some(bytes) {
            problems.push(format!("{template_id}: manifest byte count is stale"));
        }
    }

    for entry in walkdir::WalkDir::new(templates_dir)
        .into_iter()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("tpl") {
            continue;
        }
        let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !expected_files.contains(&resolved) {
            problems.push(format!(
                "{}: versioned template is not listed in {}",
                path.display(),
                manifest_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("manifest.json")
            ));
        }
    }
    Ok(problems)
}

#[derive(Default)]
struct BTreeMapCache {
    inner: std::collections::BTreeMap<PathBuf, String>,
}

impl BTreeMapCache {
    fn contains(&self, path: &Path) -> bool {
        self.inner.contains_key(path)
    }
    fn insert(&mut self, path: PathBuf, text: String) {
        self.inner.insert(path, text);
    }
    fn get(&self, path: &Path) -> &str {
        self.inner.get(path).map(String::as_str).unwrap_or("")
    }
}

fn bump_patch(version: &str) -> String {
    let mut parts: Vec<String> = version.split('.').map(str::to_string).collect();
    if parts.len() == 3 {
        if let Ok(patch) = parts[2].parse::<u64>() {
            parts[2] = (patch + 1).to_string();
        }
    }
    parts.join(".")
}

fn update(
    cli_root: &Path,
    templates_dir: &Path,
    manifest_path: &Path,
) -> Result<Vec<String>, InputError> {
    let mut manifest = load_manifest(manifest_path)?;
    let mut changed = Vec::new();
    let templates = manifest
        .get_mut("templates")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| InputError("templates missing".into()))?;
    for entry in templates.iter_mut() {
        let template_id = entry["id"].as_str().unwrap_or("").to_string();
        let source_path = cli_root.join(entry["source"]["file"].as_str().unwrap_or(""));
        let source = fs::read_to_string(&source_path).map_err(|e| {
            InputError(format!(
                "{template_id}: cannot read CLI source {}: {e}",
                source_path.display()
            ))
        })?;
        let embedded = extract_template(&source, entry["source"]["anchor"].as_str().unwrap_or(""))
            .map_err(|e| InputError(format!("{template_id}: {}: {e}", source_path.display())))?;
        let canonical_path = templates_dir.join(entry["path"].as_str().unwrap_or(""));
        let previous = fs::read_to_string(&canonical_path).ok();
        if previous.as_deref() != Some(embedded.as_str()) {
            if let Some(parent) = canonical_path.parent() {
                fs::create_dir_all(parent).map_err(|e| InputError(e.to_string()))?;
            }
            fs::write(&canonical_path, &embedded).map_err(|e| InputError(e.to_string()))?;
            if previous.is_some()
                && entry
                    .get("sha256")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .is_some()
            {
                let version = entry["version"].as_str().unwrap_or("0.0.0").to_string();
                entry["version"] = Value::String(bump_patch(&version));
            }
            changed.push(format!(
                "{template_id} {}",
                entry["version"].as_str().unwrap_or("")
            ));
        }
        entry["sha256"] = Value::String(digest(&embedded));
        entry["bytes"] = Value::from(embedded.as_bytes().len() as u64);
    }
    let set_version = manifest["template_set_version"]
        .as_str()
        .unwrap_or("0.0.0")
        .to_string();
    let new_set = if changed.is_empty() {
        set_version
    } else {
        bump_patch(&set_version)
    };
    manifest["template_set_version"] = Value::String(new_set);
    let pretty = serde_json::to_string_pretty(&manifest).map_err(|e| InputError(e.to_string()))?;
    fs::write(manifest_path, format!("{pretty}\n")).map_err(|e| InputError(e.to_string()))?;
    Ok(changed)
}

fn self_test() -> ToolResult {
    let dir = match tempdir() {
        Ok(d) => d,
        Err(e) => return ToolResult::Fail(e.to_string()),
    };
    let root = dir.path();
    let cli_root = root.join("cli");
    let source = cli_root.join("src/project.rs");
    if let Err(e) = fs::create_dir_all(source.parent().unwrap()) {
        return ToolResult::Fail(e.to_string());
    }
    let original = "const RAW: &str = r#\"raw @NAME@\n\"#;\n\
                    let rendered = format!(\n        \"rendered {name}\\n\"\n    );\n";
    if let Err(e) = fs::write(&source, original) {
        return ToolResult::Fail(e.to_string());
    }
    let templates = root.join("templates");
    if let Err(e) = fs::create_dir_all(templates.join("cli/project")) {
        return ToolResult::Fail(e.to_string());
    }
    if let Err(e) = fs::write(templates.join("cli/project/raw.tpl"), "raw @NAME@\n") {
        return ToolResult::Fail(e.to_string());
    }
    if let Err(e) = fs::write(
        templates.join("cli/project/rendered.tpl"),
        "rendered {name}\n",
    ) {
        return ToolResult::Fail(e.to_string());
    }
    let manifest_path = templates.join("manifest.json");

    let write_manifest = |raw: &str, rendered: &str| -> Result<(), String> {
        let manifest = serde_json::json!({
            "schema": SCHEMA_VERSION,
            "template_set_version": "1.0.0",
            "templates": [
                {
                    "id": "cli/project/raw",
                    "version": "1.0.0",
                    "path": "cli/project/raw.tpl",
                    "source": {"file": "src/project.rs", "anchor": "const RAW: &str ="},
                    "sha256": digest(raw),
                    "bytes": raw.len(),
                },
                {
                    "id": "cli/project/rendered",
                    "version": "1.0.0",
                    "path": "cli/project/rendered.tpl",
                    "source": {"file": "src/project.rs", "anchor": "let rendered ="},
                    "sha256": digest(rendered),
                    "bytes": rendered.len(),
                }
            ]
        });
        fs::write(&manifest_path, manifest.to_string()).map_err(|e| e.to_string())
    };

    let mut cases = 0;
    if let Err(e) = write_manifest("raw @NAME@\n", "rendered {name}\n") {
        return ToolResult::Fail(e);
    }
    match verify(&cli_root, &templates, &manifest_path) {
        Ok(problems) if problems.is_empty() => cases += 1,
        Ok(problems) => {
            return ToolResult::Fail(format!(
                "self-test: a matching fixture was reported as drift: {problems:?}"
            ));
        }
        Err(e) => return ToolResult::Fail(e.0),
    }

    let original_text = fs::read_to_string(&source).unwrap_or_default();
    let _ = fs::write(
        &source,
        original_text.replace("rendered {name}", "rendered {title}"),
    );
    match verify(&cli_root, &templates, &manifest_path) {
        Ok(problems)
            if problems
                .iter()
                .any(|p| p.contains("rendered") && p.contains("drifted")) =>
        {
            cases += 1;
        }
        Ok(problems) => {
            return ToolResult::Fail(format!(
                "self-test: embedded drift was not detected: {problems:?}"
            ));
        }
        Err(e) => return ToolResult::Fail(e.0),
    }
    let _ = fs::write(&source, &original_text);

    let _ = fs::write(templates.join("cli/project/raw.tpl"), "raw @OTHER@\n");
    match verify(&cli_root, &templates, &manifest_path) {
        Ok(problems)
            if problems
                .iter()
                .any(|p| p.contains("raw") && p.contains("drifted")) =>
        {
            cases += 1;
        }
        Ok(problems) => {
            return ToolResult::Fail(format!(
                "self-test: versioned drift was not detected: {problems:?}"
            ));
        }
        Err(e) => return ToolResult::Fail(e.0),
    }
    let _ = fs::write(templates.join("cli/project/raw.tpl"), "raw @NAME@\n");

    let _ = fs::write(
        &source,
        original_text.replace("const RAW: &str =", "const RAW_OTHER: &str ="),
    );
    match verify(&cli_root, &templates, &manifest_path) {
        Ok(problems)
            if problems
                .iter()
                .any(|p| p.contains("raw") && p.contains("anchor not found")) =>
        {
            cases += 1;
        }
        Ok(problems) => {
            return ToolResult::Fail(format!(
                "self-test: a missing anchor was not detected: {problems:?}"
            ));
        }
        Err(e) => return ToolResult::Fail(e.0),
    }
    let _ = fs::write(&source, &original_text);

    let _ = fs::write(&manifest_path, "{ not json");
    match verify(&cli_root, &templates, &manifest_path) {
        Err(_) => cases += 1,
        Ok(_) => return ToolResult::Fail("self-test: malformed manifest was accepted".into()),
    }

    if let Err(e) = write_manifest("raw @NAME@\n", "rendered {name}\n") {
        return ToolResult::Fail(e);
    }
    let _ = fs::write(
        &source,
        original_text.replace("rendered {name}", "rendered {title}"),
    );
    match update(&cli_root, &templates, &manifest_path) {
        Ok(changed) if changed == ["cli/project/rendered 1.0.1".to_string()] => {}
        Ok(changed) => {
            return ToolResult::Fail(format!(
                "self-test: update did not bump the patch version: {changed:?}"
            ));
        }
        Err(e) => return ToolResult::Fail(e.0),
    }
    match verify(&cli_root, &templates, &manifest_path) {
        Ok(problems) if problems.is_empty() => cases += 1,
        Ok(_) => return ToolResult::Fail("self-test: update left drift behind".into()),
        Err(e) => return ToolResult::Fail(e.0),
    }

    ToolResult::Ok(format!("self-test: ok ({cases} cases)"))
}

pub fn run(
    integration_root: &Path,
    ecosystem_root: &Path,
    cli_root: Option<&Path>,
    templates: Option<&Path>,
    manifest: Option<&Path>,
    update_flag: bool,
    self_test_flag: bool,
) -> ToolResult {
    if self_test_flag {
        return self_test();
    }
    let cli_root = cli_root
        .map(Path::to_path_buf)
        .unwrap_or_else(|| ecosystem_root.join("axvora/apps/cli"));
    let templates_dir = templates
        .map(Path::to_path_buf)
        .unwrap_or_else(|| integration_root.join("templates"));
    let manifest_path = manifest
        .map(Path::to_path_buf)
        .unwrap_or_else(|| templates_dir.join("manifest.json"));
    if !cli_root.is_dir() {
        return ToolResult::Usage(format!("CLI source not found: {}", cli_root.display()));
    }
    if update_flag {
        return match update(&cli_root, &templates_dir, &manifest_path) {
            Ok(changed) if changed.is_empty() => ToolResult::Ok("templates up to date".into()),
            Ok(changed) => ToolResult::Ok(
                changed
                    .into_iter()
                    .map(|e| format!("updated {e}"))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Err(e) => ToolResult::Usage(e.0),
        };
    }
    match verify(&cli_root, &templates_dir, &manifest_path) {
        Ok(problems) if problems.is_empty() => match load_manifest(&manifest_path) {
            Ok(manifest) => {
                let count = manifest["templates"]
                    .as_array()
                    .map(|a| a.len())
                    .unwrap_or(0);
                let set = manifest["template_set_version"]
                    .as_str()
                    .unwrap_or("")
                    .to_string();
                ToolResult::Ok(format!("templates: ok ({count} templates, set {set})"))
            }
            Err(e) => ToolResult::Usage(e.0),
        },
        Ok(problems) => {
            for problem in &problems {
                eprintln!("drift: {problem}");
            }
            ToolResult::Fail(
                "error: embedded CLI templates drifted; review the change and run --update".into(),
            )
        }
        Err(e) => ToolResult::Usage(e.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes() {
        match self_test() {
            ToolResult::Ok(_) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}
