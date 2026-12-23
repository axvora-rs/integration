//! Compare Cargo.lock before/after SBOM generation.
//!
//! Parity with the former workflow Python: ignore shrinks of `patch.unused`
//! while requiring the rest of the lock (and unused-after ⊆ unused-before).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::exit_code::ToolResult;

fn normalize_lock(value: &mut toml::Value) -> BTreeSet<String> {
    let mut unused = BTreeSet::new();
    let Some(table) = value.as_table_mut() else {
        return unused;
    };
    let Some(patch) = table.get_mut("patch").and_then(|v| v.as_table_mut()) else {
        return unused;
    };
    if let Some(unused_value) = patch.remove("unused") {
        if let Some(items) = unused_value.as_array() {
            for item in items {
                let canonical = serde_json::to_value(item)
                    .ok()
                    .and_then(|v| serde_json::to_string(&v).ok())
                    .unwrap_or_else(|| format!("{item:?}"));
                unused.insert(canonical);
            }
        }
    }
    if patch.is_empty() {
        table.remove("patch");
    }
    unused
}

fn compare_locks(before_text: &str, after_text: &str) -> Result<(), String> {
    let mut before: toml::Value =
        toml::from_str(before_text).map_err(|e| format!("before Cargo.lock: invalid TOML: {e}"))?;
    let mut after: toml::Value =
        toml::from_str(after_text).map_err(|e| format!("after Cargo.lock: invalid TOML: {e}"))?;
    let unused_before = normalize_lock(&mut before);
    let unused_after = normalize_lock(&mut after);
    if before != after {
        return Err("SBOM generation changed the resolved dependency graph".into());
    }
    if !unused_after.is_subset(&unused_before) {
        return Err("SBOM generation introduced new patch.unused entries".into());
    }
    Ok(())
}

fn run_self_test() -> ToolResult {
    let before = r#"
version = 4
[[package]]
name = "demo"
version = "1.0.0"

[[patch.unused]]
name = "old"
version = "0.1.0"

[[patch.unused]]
name = "keep"
version = "0.2.0"
"#;
    let after_ok = r#"
version = 4
[[package]]
name = "demo"
version = "1.0.0"

[[patch.unused]]
name = "keep"
version = "0.2.0"
"#;
    let after_bad_pkg = r#"
version = 4
[[package]]
name = "demo"
version = "1.0.1"
"#;
    let after_new_unused = r#"
version = 4
[[package]]
name = "demo"
version = "1.0.0"

[[patch.unused]]
name = "keep"
version = "0.2.0"

[[patch.unused]]
name = "new"
version = "0.3.0"
"#;

    let mut failures = 0;
    if compare_locks(before, after_ok).is_err() {
        println!("FAIL self-test: unused shrink should pass");
        failures += 1;
    }
    if compare_locks(before, after_bad_pkg).is_ok() {
        println!("FAIL self-test: package change should fail");
        failures += 1;
    }
    if compare_locks(before, after_new_unused).is_ok() {
        println!("FAIL self-test: new unused should fail");
        failures += 1;
    }
    if failures > 0 {
        ToolResult::Fail(format!("sbom-lock-check self-test: {failures} failure(s)"))
    } else {
        ToolResult::Ok("sbom-lock-check self-test: 3 cases passed".into())
    }
}

pub fn run(before: Option<&Path>, after: Option<&Path>, self_test: bool) -> ToolResult {
    if self_test {
        return run_self_test();
    }
    let Some(before) = before else {
        return ToolResult::Usage("--before PATH is required (or use --self-test)".into());
    };
    let after = after.unwrap_or_else(|| Path::new("Cargo.lock"));
    let before_text = match fs::read_to_string(before) {
        Ok(text) => text,
        Err(e) => return ToolResult::Fail(format!("read {}: {e}", before.display())),
    };
    let after_text = match fs::read_to_string(after) {
        Ok(text) => text,
        Err(e) => return ToolResult::Fail(format!("read {}: {e}", after.display())),
    };
    match compare_locks(&before_text, &after_text) {
        Ok(()) => ToolResult::Ok("Cargo.lock OK (patch.unused shrink allowed)".into()),
        Err(message) => ToolResult::Fail(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes() {
        match run(None, None, true) {
            ToolResult::Ok(_) => {}
            other => panic!("unexpected: {other:?}"),
        }
    }
}
