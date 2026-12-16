//! Workspace membership in the reconstructed tree, not the HEAD workspace.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

/// Cargo owns workspace membership, including inherited paths and exclusions. Fail closed if its
/// answer cannot be read or if any member ID cannot be resolved to exactly one package name.
pub(super) fn read(root: &Path) -> Result<BTreeSet<String>, String> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));
    let output = Command::new(cargo)
        .current_dir(root)
        .args(["metadata", "--format-version", "1", "--locked", "--no-deps"])
        .output()
        .map_err(|error| format!("could not read base workspace metadata: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "base workspace metadata failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let value: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|error| format!("base workspace metadata is not JSON: {error}"))?;
    let ids = value
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .ok_or("missing workspace_members")?;
    let packages = value
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("missing packages")?;
    if ids.is_empty() {
        return Err(String::from("base workspace metadata names no members"));
    }
    let mut names = BTreeSet::new();
    for id in ids {
        let id = id.as_str().ok_or("a workspace member ID is not a string")?;
        let mut found = packages
            .iter()
            .filter(|package| package.get("id").and_then(serde_json::Value::as_str) == Some(id));
        let package = found.next().ok_or("a workspace member is missing from packages")?;
        if found.next().is_some() {
            return Err(String::from("a workspace member ID occurs more than once"));
        }
        let name = package
            .get("name")
            .and_then(serde_json::Value::as_str)
            .ok_or("a workspace member has no name")?;
        if !names.insert(String::from(name)) {
            return Err(String::from("workspace package names are not unique"));
        }
    }
    Ok(names)
}
