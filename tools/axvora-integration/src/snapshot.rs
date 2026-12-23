//! Ecosystem snapshot resolve + pin verification for integration CI.
//!
//! Replaces the shell/jq/sed loops that read `.github/ecosystem-snapshot.json`
//! and compare git `rev` pins in Cargo.toml manifests.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;

use crate::exit_code::ToolResult;

const PROVIDER_REPOS: &[&str] = &[
    "axvora",
    "foundation",
    "runtime",
    "data",
    "ai",
    "crypto",
    "identity",
    "messaging",
    "storage",
    "enterprise",
];

/// Resolve snapshot SHAs to GitHub Actions outputs (`name=value` lines).
pub fn resolve(snapshot_file: &Path, github_output: Option<&Path>, self_test: bool) -> ToolResult {
    if self_test {
        return self_test_resolve();
    }
    let map = match load_snapshot(snapshot_file) {
        Ok(map) => map,
        Err(error) => return ToolResult::Fail(error),
    };
    let mut lines = Vec::new();
    for repo in PROVIDER_REPOS {
        let Some(sha) = map.get(*repo) else {
            return ToolResult::Fail(format!(
                "Missing/invalid SHA for {repo} in {}",
                snapshot_file.display()
            ));
        };
        if !is_full_sha(sha) {
            return ToolResult::Fail(format!(
                "Missing/invalid SHA for {repo} in {}",
                snapshot_file.display()
            ));
        }
        lines.push(format!("{repo}={sha}"));
    }
    let body = lines.join("\n");
    if let Some(path) = github_output {
        if let Err(error) = append_github_output(path, &body) {
            return ToolResult::Fail(error);
        }
    }
    ToolResult::Ok(body)
}

/// Verify Cargo.toml git rev pins match the snapshot (skip when override set).
pub fn verify_pins(
    snapshot_file: &Path,
    manifests: &[PathBuf],
    skip: bool,
    self_test: bool,
) -> ToolResult {
    if self_test {
        return self_test_verify_pins();
    }
    if skip {
        return ToolResult::Ok("Using explicitly supplied provider snapshot".to_owned());
    }
    let map = match load_snapshot(snapshot_file) {
        Ok(map) => map,
        Err(error) => return ToolResult::Fail(error),
    };
    let mut errors = Vec::new();
    for manifest in manifests {
        match verify_manifest(manifest, &map) {
            Ok(()) => {}
            Err(list) => errors.extend(list),
        }
    }
    if errors.is_empty() {
        ToolResult::Ok(format!(
            "snapshot-verify-pins: {} manifest(s) ok",
            manifests.len()
        ))
    } else {
        ToolResult::Fail(errors.join("\n"))
    }
}

fn load_snapshot(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| format!("invalid snapshot JSON {}: {error}", path.display()))?;
    let Some(object) = value.as_object() else {
        return Err(format!("{} must be a JSON object", path.display()));
    };
    let mut map = BTreeMap::new();
    for (key, value) in object {
        let Some(sha) = value.as_str() else {
            continue;
        };
        map.insert(key.clone(), sha.to_owned());
    }
    Ok(map)
}

fn is_full_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn append_github_output(path: &Path, body: &str) -> Result<(), String> {
    use std::io::Write;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|error| format!("cannot open github output {}: {error}", path.display()))?;
    writeln!(file, "{body}")
        .map_err(|error| format!("cannot write github output {}: {error}", path.display()))?;
    Ok(())
}

fn verify_manifest(
    manifest: &Path,
    snapshot: &BTreeMap<String, String>,
) -> Result<(), Vec<String>> {
    let text = match fs::read_to_string(manifest) {
        Ok(text) => text,
        Err(error) => {
            return Err(vec![format!(
                "{}: cannot read: {error}",
                manifest.display()
            )]);
        }
    };
    let git_re = Regex::new(r#"git\s*=\s*"([^"]+)""#).expect("git regex");
    let rev_re = Regex::new(r#"rev\s*=\s*"([^"]+)""#).expect("rev regex");
    let mut errors = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let is_axvora = trimmed.starts_with("axvora = {") || trimmed.starts_with("axvora-");
        if !is_axvora || !trimmed.contains("git =") {
            continue;
        }
        let Some(name_end) = trimmed.find(" =") else {
            continue;
        };
        let name = &trimmed[..name_end];
        let Some(git_caps) = git_re.captures(trimmed) else {
            continue;
        };
        let Some(rev_caps) = rev_re.captures(trimmed) else {
            continue;
        };
        let git_url = git_caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let rev = rev_caps.get(1).map(|m| m.as_str()).unwrap_or("");
        if git_url.is_empty() || rev.is_empty() {
            continue;
        }
        let peer = peer_from_git_url(git_url);
        let expected = snapshot.get(&peer).map(String::as_str).unwrap_or("");
        if expected != rev {
            errors.push(format!(
                "{}: {} differs from provider snapshot (dep={} snapshot={})",
                manifest.display(),
                name,
                rev,
                if expected.is_empty() {
                    "missing"
                } else {
                    expected
                }
            ));
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn peer_from_git_url(git_url: &str) -> String {
    let trimmed = git_url.trim_end_matches(".git");
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
}

fn self_test_resolve() -> ToolResult {
    let dir = tempfile::tempdir().expect("tempdir");
    let snapshot = dir.path().join("snapshot.json");
    let mut object = serde_json::Map::new();
    for repo in PROVIDER_REPOS {
        object.insert(
            (*repo).to_owned(),
            Value::String("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".to_owned()),
        );
    }
    fs::write(
        &snapshot,
        serde_json::to_string_pretty(&Value::Object(object)).expect("json"),
    )
    .expect("write");
    let output = dir.path().join("github_output");
    match resolve(&snapshot, Some(&output), false) {
        ToolResult::Ok(_) => {}
        other => return ToolResult::Fail(format!("resolve self-test unexpected: {other:?}")),
    }
    let text = fs::read_to_string(&output).expect("read output");
    if !text.contains("axvora=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa") {
        return ToolResult::Fail("resolve self-test missing axvora output".into());
    }
    // Invalid SHA rejected.
    fs::write(&snapshot, r#"{"axvora":"short"}"#).expect("write");
    if matches!(resolve(&snapshot, None, false), ToolResult::Ok(_)) {
        return ToolResult::Fail("resolve self-test should reject short SHA".into());
    }
    ToolResult::Ok("snapshot-resolve self-test: PASS".to_owned())
}

fn self_test_verify_pins() -> ToolResult {
    let dir = tempfile::tempdir().expect("tempdir");
    let snapshot = dir.path().join("snapshot.json");
    fs::write(
        &snapshot,
        r#"{
  "axvora": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
  "data": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
}"#,
    )
    .expect("write");
    let manifest = dir.path().join("Cargo.toml");
    fs::write(
        &manifest,
        r#"
[workspace.dependencies]
axvora = { version = "0.2.1", git = "https://github.com/axvora-rs/axvora", rev = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa" }
axvora-db = { version = "0.2.1", git = "https://github.com/axvora-rs/data", rev = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", default-features = false }
"#,
    )
    .expect("write");
    match verify_pins(&snapshot, std::slice::from_ref(&manifest), false, false) {
        ToolResult::Ok(_) => {}
        other => return ToolResult::Fail(format!("verify-pins ok case failed: {other:?}")),
    }
    fs::write(
        &manifest,
        r#"
axvora-db = { version = "0.2.1", git = "https://github.com/axvora-rs/data", rev = "cccccccccccccccccccccccccccccccccccccccc", default-features = false }
"#,
    )
    .expect("write");
    if matches!(
        verify_pins(&snapshot, &[manifest], false, false),
        ToolResult::Ok(_)
    ) {
        return ToolResult::Fail("verify-pins should reject mismatched rev".into());
    }
    match verify_pins(&snapshot, &[], true, false) {
        ToolResult::Ok(msg) if msg.contains("explicitly supplied") => {}
        other => return ToolResult::Fail(format!("skip path failed: {other:?}")),
    }
    ToolResult::Ok("snapshot-verify-pins self-test: PASS".to_owned())
}
