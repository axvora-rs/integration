//! Structurally validate CycloneDX SBOM documents.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tempfile::tempdir;

use crate::exit_code::ToolResult;

const SUPPORTED_SPEC_VERSIONS: &[&str] = &["1.3", "1.4", "1.5", "1.6", "1.7"];
const MANIFEST_NAMES: &[&str] = &["summary.tsv"];

#[derive(Debug)]
struct InvalidSbom(String);

impl std::fmt::Display for InvalidSbom {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn validate_document(document: &Value, where_: &str) -> Result<usize, InvalidSbom> {
    let object = document
        .as_object()
        .ok_or_else(|| InvalidSbom(format!("{where_}: document is not a JSON object")))?;
    if object.get("bomFormat").and_then(Value::as_str) != Some("CycloneDX") {
        return Err(InvalidSbom(format!(
            "{where_}: bomFormat is not 'CycloneDX'"
        )));
    }
    let spec = object.get("specVersion").and_then(Value::as_str);
    if !SUPPORTED_SPEC_VERSIONS.iter().any(|v| Some(*v) == spec) {
        return Err(InvalidSbom(format!(
            "{where_}: unsupported specVersion {spec:?}"
        )));
    }
    let components = object
        .get("components")
        .and_then(Value::as_array)
        .ok_or_else(|| InvalidSbom(format!("{where_}: no components")))?;
    if components.is_empty() {
        return Err(InvalidSbom(format!("{where_}: no components")));
    }
    for (index, component) in components.iter().enumerate() {
        let component = component
            .as_object()
            .ok_or_else(|| InvalidSbom(format!("{where_}: component[{index}] is not an object")))?;
        if component
            .get("type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err(InvalidSbom(format!(
                "{where_}: component[{index}] has no type"
            )));
        }
        if component
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .is_none()
        {
            return Err(InvalidSbom(format!(
                "{where_}: component[{index}] has no name"
            )));
        }
        if let Some(purl) = component.get("purl") {
            let purl = purl.as_str().unwrap_or("");
            if !purl.starts_with("pkg:") {
                return Err(InvalidSbom(format!(
                    "{where_}: component[{index}] has a non-purl reference"
                )));
            }
        }
    }
    Ok(components.len())
}

fn iter_sbom_files(path: &Path) -> Result<Vec<PathBuf>, InvalidSbom> {
    if path.is_file() {
        return Ok(vec![path.to_path_buf()]);
    }
    let mut files = Vec::new();
    let walker = walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok());
    for entry in walker {
        let candidate = entry.path();
        if candidate.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = candidate.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if MANIFEST_NAMES.contains(&name) {
            continue;
        }
        files.push(candidate.to_path_buf());
    }
    files.sort();
    Ok(files)
}

fn validate_path(path: &Path) -> Result<(usize, usize), InvalidSbom> {
    let files = iter_sbom_files(path)?;
    if files.is_empty() {
        return Err(InvalidSbom(format!(
            "{}: no SBOM JSON files found",
            path.display()
        )));
    }
    let mut total = 0;
    let mut lines = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file)
            .map_err(|e| InvalidSbom(format!("{}: {e}", file.display())))?;
        let document: Value = serde_json::from_str(&text)
            .map_err(|e| InvalidSbom(format!("{}: invalid JSON: {e}", file.display())))?;
        let count = validate_document(&document, &file.display().to_string())?;
        total += count;
        lines.push(format!("ok {} ({count} components)", file.display()));
    }
    for line in &lines {
        println!("{line}");
    }
    Ok((files.len(), total))
}

fn run_self_test() -> ToolResult {
    let valid = serde_json::json!({
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "components": [{
            "type": "library",
            "name": "serde",
            "version": "1.0.0",
            "purl": "pkg:cargo/serde@1.0.0",
        }]
    });
    let cases: Vec<(&str, Value, bool)> = vec![
        ("valid minimal", valid.clone(), true),
        (
            "wrong bomFormat",
            {
                let mut v = valid.clone();
                v["bomFormat"] = Value::String("SPDX".into());
                v
            },
            false,
        ),
        (
            "unsupported spec",
            {
                let mut v = valid.clone();
                v["specVersion"] = Value::String("9.9".into());
                v
            },
            false,
        ),
        (
            "missing components",
            serde_json::json!({"bomFormat": "CycloneDX", "specVersion": "1.5"}),
            false,
        ),
        (
            "empty components",
            {
                let mut v = valid.clone();
                v["components"] = Value::Array(vec![]);
                v
            },
            false,
        ),
        (
            "component without name",
            {
                let mut v = valid.clone();
                v["components"] = serde_json::json!([{"type": "library"}]);
                v
            },
            false,
        ),
        (
            "component without type",
            {
                let mut v = valid.clone();
                v["components"] = serde_json::json!([{"name": "x"}]);
                v
            },
            false,
        ),
        (
            "non-purl reference",
            {
                let mut v = valid.clone();
                v["components"] =
                    serde_json::json!([{"type": "library", "name": "x", "purl": "http://x"}]);
                v
            },
            false,
        ),
    ];

    let mut failures = 0;
    for (label, document, expected) in &cases {
        let passed = validate_document(document, label).is_ok();
        if passed != *expected {
            println!("FAIL self-test: {label} (expected valid={expected})");
            failures += 1;
        }
    }

    match tempdir() {
        Ok(dir) => {
            let bom = dir.path().join("bom.json");
            if fs::write(&bom, valid.to_string()).is_err() {
                println!("FAIL self-test: could not write fixture");
                failures += 1;
            } else {
                match validate_path(dir.path()) {
                    Ok((files, components)) if files == 1 && components == 1 => {}
                    Ok(counts) => {
                        println!("FAIL self-test: directory counts {counts:?} != (1, 1)");
                        failures += 1;
                    }
                    Err(error) => {
                        println!("FAIL self-test: valid directory rejected: {error}");
                        failures += 1;
                    }
                }
            }
        }
        Err(error) => {
            println!("FAIL self-test: tempdir: {error}");
            failures += 1;
        }
    }

    if failures > 0 {
        ToolResult::Fail(format!("SBOM checker self-test: {failures} failure(s)"))
    } else {
        ToolResult::Ok(format!(
            "SBOM checker self-test: all {} cases passed",
            cases.len() + 1
        ))
    }
}

pub fn run(path: Option<&Path>, self_test: bool) -> ToolResult {
    if self_test {
        return run_self_test();
    }
    let Some(path) = path else {
        return ToolResult::Usage("a path is required (or use --self-test)".into());
    };
    match validate_path(path) {
        Ok((files, components)) => ToolResult::Ok(format!(
            "validated {files} SBOM(s), {components} components total"
        )),
        Err(error) => ToolResult::Fail(format!("invalid SBOM: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes() {
        match run(None, true) {
            ToolResult::Ok(_) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}
