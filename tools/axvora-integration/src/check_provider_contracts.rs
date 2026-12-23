//! Fail-closed contract coverage for AXVORA provider implementations.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use regex::Regex;
use serde_json::Value;
use tempfile::tempdir;

use crate::exit_code::ToolResult;

const SCHEMA: u64 = 1;
const BLANKET_TYPES: &[&str] = &["Arc", "Box", "Rc", "Vec", "&", "Cow"];

#[derive(Debug)]
struct ContractError(String);

impl std::fmt::Display for ContractError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn short_type(full: &str) -> &str {
    full.rsplit("::").next().unwrap_or(full)
}

fn is_test_path(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    path.components().any(|c| c.as_os_str() == "tests")
        || name == "tests.rs"
        || name == "test.rs"
        || name.ends_with("_tests.rs")
        || name.ends_with("_test.rs")
}

fn iter_source_files<'a>(
    root: &'a Path,
    repositories: &'a [String],
) -> Result<Vec<(String, PathBuf)>, ContractError> {
    let mut out = Vec::new();
    for repo in repositories {
        let base = root.join(repo);
        if !base.is_dir() {
            return Err(ContractError(format!(
                "configured repository {repo:?} is missing at {}",
                base.display()
            )));
        }
        for entry in walkdir::WalkDir::new(&base)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            // Only skip hidden/target segments under the repository root, not
            // elsewhere in the absolute path (temp dirs often start with '.').
            let relative = path.strip_prefix(&base).unwrap_or(path);
            if relative.components().any(|c| {
                let s = c.as_os_str().to_string_lossy();
                s == "target" || s.starts_with('.')
            }) {
                continue;
            }
            if is_test_path(path) {
                continue;
            }
            out.push((repo.clone(), path.to_path_buf()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Ok(out)
}

fn public_type_names(
    root: &Path,
    repositories: &[String],
) -> Result<BTreeSet<String>, ContractError> {
    let pub_type_re = Regex::new(
        r"(?m)^\s*pub(?:\([^)]*\))?\s+(?:struct|enum|trait|type)\s+(?P<name>[A-Za-z_][A-Za-z0-9_]*)",
    )
    .expect("regex");
    let mut names = BTreeSet::new();
    for (_repo, path) in iter_source_files(root, repositories)? {
        let text = fs::read_to_string(&path).unwrap_or_default();
        for caps in pub_type_re.captures_iter(&text) {
            if let Some(name) = caps.name("name") {
                names.insert(name.as_str().to_string());
            }
        }
    }
    Ok(names)
}

fn discover(
    root: &Path,
    watched: &[String],
    repositories: &[String],
) -> Result<Vec<(String, String, String, String)>, ContractError> {
    let impl_re = Regex::new(
        r"^\s*impl(?:\s*<[^>]*>)?\s+(?P<trait>[A-Za-z_][A-Za-z0-9_]*)(?:\s*<[^>]*>)?\s+for\s+(?P<type>(?:[A-Za-z_][A-Za-z0-9_]*::)*[A-Za-z_][A-Za-z0-9_]*)",
    )
    .expect("regex");
    let watched_set: BTreeSet<_> = watched.iter().cloned().collect();
    let public = public_type_names(root, repositories)?;
    let mut found = Vec::new();
    for (repo, path) in iter_source_files(root, repositories)? {
        let text = fs::read_to_string(&path)
            .map_err(|e| ContractError(format!("cannot read {}: {e}", path.display())))?;
        for (number, line) in text.lines().enumerate() {
            let Some(caps) = impl_re.captures(line) else {
                continue;
            };
            let trait_name = caps.name("trait").map(|m| m.as_str()).unwrap_or("");
            if !watched_set.contains(trait_name) {
                continue;
            }
            let provider = short_type(caps.name("type").map(|m| m.as_str()).unwrap_or(""));
            if BLANKET_TYPES.contains(&provider) {
                continue;
            }
            if !public.contains(provider) {
                continue;
            }
            let relative = path
                .strip_prefix(root.join(&repo))
                .unwrap_or(&path)
                .display()
                .to_string();
            found.push((
                trait_name.to_string(),
                provider.to_string(),
                repo.clone(),
                format!("{relative}:{}", number + 1),
            ));
        }
    }
    Ok(found)
}

fn load_registry(path: &Path) -> Result<Value, ContractError> {
    let text = fs::read_to_string(path)
        .map_err(|_| ContractError(format!("registry not found: {}", path.display())))?;
    let registry: Value = serde_json::from_str(&text)
        .map_err(|e| ContractError(format!("registry is not valid JSON: {e}")))?;
    if registry.get("schema").and_then(Value::as_u64) != Some(SCHEMA) {
        return Err(ContractError(format!("registry schema must be {SCHEMA}")));
    }
    for key in ["watched_traits", "repositories", "providers"] {
        if registry.get(key).is_none() {
            return Err(ContractError(format!("registry is missing {key:?}")));
        }
    }
    let watched = registry["watched_traits"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if watched.is_empty() {
        return Err(ContractError(
            "watched_traits must be non-empty and unique".into(),
        ));
    }
    let mut unique = BTreeSet::new();
    for item in &watched {
        let Some(s) = item.as_str() else {
            return Err(ContractError(
                "watched_traits must be non-empty and unique".into(),
            ));
        };
        if !unique.insert(s.to_string()) {
            return Err(ContractError(
                "watched_traits must be non-empty and unique".into(),
            ));
        }
    }
    let mut seen = BTreeMap::new();
    for entry in registry["providers"].as_array().into_iter().flatten() {
        for key in ["trait", "type", "contract"] {
            if entry.get(key).is_none() {
                return Err(ContractError(format!(
                    "provider entry is missing {key:?}: {entry}"
                )));
            }
        }
        let identity = (
            entry["trait"].as_str().unwrap_or("").to_string(),
            entry["type"].as_str().unwrap_or("").to_string(),
        );
        if seen.contains_key(&identity) {
            return Err(ContractError(format!(
                "duplicate provider entry {}:{} in the registry",
                identity.0, identity.1
            )));
        }
        seen.insert(identity, entry.clone());
    }
    Ok(registry)
}

fn validate_contract(root: &Path, registry: &Value, entry: &Value) -> Result<(), ContractError> {
    let contract = &entry["contract"];
    let kind = contract.get("kind").and_then(Value::as_str).unwrap_or("");
    let label = format!(
        "{}:{}",
        entry["trait"].as_str().unwrap_or(""),
        entry["type"].as_str().unwrap_or("")
    );
    if kind == "blanket" {
        let inherits = contract
            .get("inherits")
            .and_then(Value::as_str)
            .unwrap_or("");
        let identities: BTreeSet<_> = registry["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|c| {
                (
                    c["trait"].as_str().unwrap_or("").to_string(),
                    c["type"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        if inherits != "*" {
            let mut parts = inherits.splitn(2, ':');
            let left = parts.next().unwrap_or("").to_string();
            let right = parts.next().unwrap_or("").to_string();
            if !identities.contains(&(left, right)) {
                return Err(ContractError(format!(
                    "{label}: blanket inherits unknown provider {inherits:?}"
                )));
            }
        }
        return Ok(());
    }
    if kind != "rust-test" && kind != "suite" {
        return Err(ContractError(format!(
            "{label}: unknown contract kind {kind:?}"
        )));
    }
    let repo = contract.get("repo").and_then(Value::as_str).unwrap_or("");
    let relative = contract.get("path").and_then(Value::as_str).unwrap_or("");
    if repo.is_empty() || relative.is_empty() {
        return Err(ContractError(format!(
            "{label}: contract needs repo and path"
        )));
    }
    let source = root.join(repo).join(relative);
    if !source.is_file() {
        return Err(ContractError(format!(
            "{label}: contract file does not exist: {}",
            source.display()
        )));
    }
    let text = fs::read_to_string(&source).unwrap_or_default();
    if let Some(test) = contract.get("test").and_then(Value::as_str) {
        let pattern = format!(r"\bfn\s+{}\s*\(", regex::escape(test));
        let re = Regex::new(&pattern).expect("regex");
        if !re.is_match(&text) {
            return Err(ContractError(format!(
                "{label}: {} has no test function {test:?}",
                source.display()
            )));
        }
    } else if kind == "rust-test" {
        return Err(ContractError(format!(
            "{label}: rust-test contract needs a test name"
        )));
    } else {
        let has_test = Regex::new(r"#\[(tokio::)?test")
            .expect("regex")
            .is_match(&text)
            || text.contains("#[ignore");
        if !has_test {
            return Err(ContractError(format!(
                "{label}: suite {} contains no test",
                source.display()
            )));
        }
    }
    Ok(())
}

fn check(root: &Path, registry_path: &Path, verbose: bool) -> Result<Vec<String>, ContractError> {
    let registry = load_registry(registry_path)?;
    let registered: BTreeMap<(String, String), Value> = registry["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            (
                (
                    entry["trait"].as_str().unwrap_or("").to_string(),
                    entry["type"].as_str().unwrap_or("").to_string(),
                ),
                entry.clone(),
            )
        })
        .collect();

    for entry in registry["providers"].as_array().into_iter().flatten() {
        validate_contract(root, &registry, entry)?;
    }

    let watched: Vec<String> = registry["watched_traits"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let repositories: Vec<String> = registry["repositories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    let discovered = discover(root, &watched, &repositories)?;
    let mut missing = Vec::new();
    for (trait_name, provider, repo, location) in &discovered {
        if !registered.contains_key(&(trait_name.clone(), provider.clone())) {
            missing.push(format!(
                "{trait_name}:{provider} implemented at {repo}/{location}"
            ));
        }
    }
    if !missing.is_empty() {
        return Err(ContractError(format!(
            "providers without a contract entry (add one to contracts/providers.json):\n  {}",
            missing.join("\n  ")
        )));
    }
    if verbose {
        for (trait_name, provider, _repo, location) in &discovered {
            let contract = &registered[&(trait_name.clone(), provider.clone())]["contract"];
            let target = contract
                .get("test")
                .or_else(|| contract.get("path"))
                .or_else(|| contract.get("inherits"))
                .cloned()
                .unwrap_or(Value::Null);
            println!(
                "  {trait_name}:{provider} -> {} {target} ({location})",
                contract["kind"].as_str().unwrap_or("")
            );
        }
    }
    let mut traits: BTreeSet<String> = BTreeSet::new();
    for (trait_name, _, _, _) in discovered {
        traits.insert(trait_name);
    }
    Ok(traits.into_iter().collect())
}

fn write_file(path: &Path, text: &str) -> Result<(), ContractError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| ContractError(e.to_string()))?;
    }
    fs::write(path, text).map_err(|e| ContractError(e.to_string()))
}

fn self_test() -> ToolResult {
    let dir = match tempdir() {
        Ok(d) => d,
        Err(e) => return ToolResult::Fail(format!("tempdir: {e}")),
    };
    let root = dir.path();
    let registry_path = root.join("providers.json");
    let repo = root.join("sample");
    let provider = repo.join("crates/demo/src/provider.rs");
    let suite = repo.join("crates/demo/tests/contract.rs");
    if let Err(e) = write_file(&provider, "") {
        return ToolResult::Fail(e.0);
    }
    if let Err(e) = fs::write(
        &provider,
        "pub struct GoodProvider;\n\
         impl DatabaseProvider for GoodProvider {}\n\
         pub struct NewProvider;\n\
         impl DatabaseProvider for NewProvider {}\n\
         struct TestDouble;\n\
         impl DatabaseProvider for TestDouble {}\n",
    ) {
        return ToolResult::Fail(e.to_string());
    }
    if let Err(e) = write_file(&suite, "#[test]\nfn good_provider_contract() {}\n") {
        return ToolResult::Fail(e.0);
    }

    let registry = |providers: Value| {
        serde_json::json!({
            "schema": SCHEMA,
            "watched_traits": ["DatabaseProvider"],
            "repositories": ["sample"],
            "providers": providers,
        })
    };
    let good = serde_json::json!({
        "trait": "DatabaseProvider",
        "type": "GoodProvider",
        "contract": {
            "kind": "rust-test",
            "repo": "sample",
            "path": "crates/demo/tests/contract.rs",
            "test": "good_provider_contract",
        }
    });

    let expect_failure = |providers: Value, needle: &str, label: &str| -> Result<(), String> {
        fs::write(&registry_path, registry(providers).to_string()).map_err(|e| e.to_string())?;
        match check(root, &registry_path, false) {
            Err(error) if error.0.contains(needle) => Ok(()),
            Err(error) => Err(format!(
                "self-test {label}: failure mentioned {error}, wanted {needle:?}"
            )),
            Ok(_) => Err(format!(
                "self-test {label}: expected a failure, got success"
            )),
        }
    };

    if let Err(e) = expect_failure(
        serde_json::json!([good.clone()]),
        "NewProvider",
        "unmapped provider",
    ) {
        return ToolResult::Fail(e);
    }

    let mut mapped = good.clone();
    mapped["type"] = Value::String("NewProvider".into());
    if let Err(e) = fs::write(
        &registry_path,
        registry(serde_json::json!([good.clone(), mapped.clone()])).to_string(),
    ) {
        return ToolResult::Fail(e.to_string());
    }
    if let Err(e) = check(root, &registry_path, false) {
        return ToolResult::Fail(format!("mapped tree failed: {e}"));
    }

    let mut broken = good.clone();
    broken["contract"]["test"] = Value::String("does_not_exist".into());
    if let Err(e) = expect_failure(
        serde_json::json!([broken, mapped.clone()]),
        "does_not_exist",
        "missing test",
    ) {
        return ToolResult::Fail(e);
    }
    if let Err(e) = expect_failure(
        serde_json::json!([good.clone(), good.clone()]),
        "duplicate provider",
        "duplicate entry",
    ) {
        return ToolResult::Fail(e);
    }
    let blanket = serde_json::json!({
        "trait": "DatabaseProvider",
        "type": "Wrapper",
        "contract": {"kind": "blanket", "inherits": "DatabaseProvider:Unknown"}
    });
    if let Err(e) = expect_failure(
        serde_json::json!([good, mapped, blanket]),
        "inherits unknown",
        "blanket inherits",
    ) {
        return ToolResult::Fail(e);
    }

    ToolResult::Ok(
        "self-test: OK (fails closed on an unmapped provider, a missing test,\n\
                    a duplicate entry and an unknown blanket inheritance)"
            .into(),
    )
}

pub fn run(
    ecosystem_root: &Path,
    integration_root: &Path,
    registry: Option<&Path>,
    list: bool,
    verbose: bool,
    self_test_flag: bool,
) -> ToolResult {
    if self_test_flag {
        return self_test();
    }
    let registry_path = registry
        .map(Path::to_path_buf)
        .unwrap_or_else(|| integration_root.join("contracts/providers.json"));
    if list {
        let loaded = match load_registry(&registry_path) {
            Ok(r) => r,
            Err(e) => return ToolResult::Fail(format!("error: {e}")),
        };
        let registered: BTreeSet<_> = loaded["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|e| {
                (
                    e["trait"].as_str().unwrap_or("").to_string(),
                    e["type"].as_str().unwrap_or("").to_string(),
                )
            })
            .collect();
        let watched: Vec<String> = loaded["watched_traits"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        let repositories: Vec<String> = loaded["repositories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        match discover(ecosystem_root, &watched, &repositories) {
            Ok(found) => {
                let mut lines = Vec::new();
                for (trait_name, provider, repo, location) in found {
                    let state = if registered.contains(&(trait_name.clone(), provider.clone())) {
                        "registered"
                    } else {
                        "MISSING"
                    };
                    lines.push(format!(
                        "{state:10} {trait_name}:{provider} ({repo}/{location})"
                    ));
                }
                return ToolResult::Ok(lines.join("\n"));
            }
            Err(e) => return ToolResult::Fail(format!("error: {e}")),
        }
    }
    match check(ecosystem_root, &registry_path, verbose) {
        Ok(traits) => ToolResult::Ok(format!(
            "provider contracts: OK ({} trait families covered: {})",
            traits.len(),
            traits.join(", ")
        )),
        Err(e) => ToolResult::Fail(format!("error: {e}")),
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
