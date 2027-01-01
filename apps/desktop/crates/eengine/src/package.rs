//! A package's validation, with genUI's rules.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use eui_core::host::PackageIssue;

/// A JSON-pointer issue (genUI's `PackageIssue`, serialisable).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub path: String,
    pub message: String,
}

impl From<PackageIssue> for Issue {
    fn from(i: PackageIssue) -> Self {
        Issue { path: i.path, message: i.message }
    }
}

/// A package's issues against the core catalogs and the host's `extensions`
/// (genUI's `validatePackage`).
pub fn validate(pkg: &Value, extensions: &[String]) -> Vec<Issue> {
    eui_core::host::validate_package(pkg, &eui_core::host::supported_catalog_ids(extensions)).into_iter().map(Issue::from).collect()
}
