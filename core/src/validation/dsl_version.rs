//! DSL version range validation (ported from the TypeScript SDK's
//! `WorkflowHooks.preValidation`).
//!
//! A workflow is only valid when its `document.dsl` version satisfies the
//! range of DSL versions supported by this SDK. Pre-release versions are
//! compared using standard SemVer 2.0 precedence rules (equivalent to the
//! TypeScript SDK's `semver.satisfies(dsl, range, { includePrerelease: true })`).

use super::{ValidationResult, ValidationRule};

/// The DSL schema version implemented by this SDK
pub const SCHEMA_VERSION: &str = "1.0.3";

/// The range of DSL versions supported by this SDK
pub const SUPPORTED_DSL_VERSIONS: &str = ">=1.0.0-0 <=1.0.3";

/// Minimum supported DSL version (inclusive)
const MIN_DSL_VERSION: SemVerConst = SemVerConst {
    major: 1,
    minor: 0,
    patch: 0,
    prerelease: Some(&["0"]),
};

/// Maximum supported DSL version (inclusive)
const MAX_DSL_VERSION: SemVerConst = SemVerConst {
    major: 1,
    minor: 0,
    patch: 3,
    prerelease: None,
};

/// A parsed semantic version with optional pre-release identifiers
#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    /// Pre-release identifiers (dot separated). `None` = final release.
    prerelease: Option<Vec<String>>,
}

/// A version boundary constant with borrowed pre-release identifiers
struct SemVerConst {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Option<&'static [&'static str]>,
}

impl SemVer {
    /// Parses a semantic version string. Build metadata (`+...`) is ignored
    /// for precedence per SemVer 2.0. Returns None if the string is not a
    /// valid semantic version.
    fn parse(version: &str) -> Option<Self> {
        // Strip build metadata — it does not affect precedence
        let version = version.split('+').next()?;
        let (core, prerelease) = match version.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (version, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let prerelease = prerelease.map(|pre| pre.split('.').map(|s| s.to_string()).collect());
        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    /// SemVer 2.0 precedence comparison
    fn cmp_precedence(&self, other: &SemVerConst) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match self.major.cmp(&other.major) {
            Ordering::Equal => {}
            ord => return ord,
        }
        match self.minor.cmp(&other.minor) {
            Ordering::Equal => {}
            ord => return ord,
        }
        match self.patch.cmp(&other.patch) {
            Ordering::Equal => {}
            ord => return ord,
        }
        // A version without pre-release has higher precedence than one with
        match (&self.prerelease, other.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => compare_prerelease_ids(a, b),
        }
    }
}

/// Compares two pre-release identifier lists per SemVer 2.0 rules:
/// numeric identifiers compare numerically and have lower precedence than
/// alphanumeric identifiers; a shorter set precedes a longer one when all
/// preceding identifiers are equal.
fn compare_prerelease_ids(a: &[String], b: &[&str]) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for (left, right) in a.iter().zip(b.iter()) {
        let left_num = left.parse::<u64>();
        let right_num = right.parse::<u64>();
        let ord = match (left_num, right_num) {
            (Ok(l), Ok(r)) => l.cmp(&r),
            (Ok(_), Err(_)) => Ordering::Less, // numeric < alphanumeric
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => left.as_str().cmp(right),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

/// Returns true when `dsl` satisfies the DSL version range supported by this
/// SDK. Unparseable versions are rejected.
pub fn is_dsl_version_supported(dsl: &str) -> bool {
    match SemVer::parse(dsl) {
        Some(v) => {
            v.cmp_precedence(&MIN_DSL_VERSION) != std::cmp::Ordering::Less
                && v.cmp_precedence(&MAX_DSL_VERSION) != std::cmp::Ordering::Greater
        }
        None => false,
    }
}

/// Validates that the workflow's DSL version satisfies the range of versions
/// supported by this SDK (port of the TypeScript SDK's workflow
/// `preValidation` hook).
pub fn validate_dsl_version_range(dsl: &str, result: &mut ValidationResult) {
    if dsl.is_empty() {
        return; // absence is handled by the default version mechanism
    }
    if !is_dsl_version_supported(dsl) {
        result.add_error_located(
            "document.dsl",
            ValidationRule::UnsupportedDslVersion,
            &format!(
                "The DSL version of the workflow '{}' does not satisfy the DSL version range supported by this SDK '{}'",
                dsl, SUPPORTED_DSL_VERSIONS
            ),
            "",
            "Workflow",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_supported_versions() {
        assert!(is_dsl_version_supported("1.0.0"));
        assert!(is_dsl_version_supported("1.0.1"));
        assert!(is_dsl_version_supported("1.0.3"));
    }

    #[test]
    fn test_unsupported_versions() {
        assert!(!is_dsl_version_supported("0.9.0"));
        assert!(!is_dsl_version_supported("3.0.0"));
        assert!(!is_dsl_version_supported("2.0.0"));
        assert!(!is_dsl_version_supported("1.1.0"));
        assert!(!is_dsl_version_supported("1.0.4"));
        assert!(!is_dsl_version_supported(""));
        assert!(!is_dsl_version_supported("not-a-version"));
    }

    #[test]
    fn test_prerelease_versions() {
        // Pre-release within the supported range
        assert!(is_dsl_version_supported("1.0.0-alpha"));
        assert!(is_dsl_version_supported("1.0.3-alpha"));
        assert!(is_dsl_version_supported("1.0.2-rc.1"));
        // Pre-release above the supported range
        assert!(!is_dsl_version_supported("2.0.0-alpha"));
        assert!(!is_dsl_version_supported("1.0.4-alpha"));
        // Pre-release ordering: 1.0.0-0 is the inclusive lower bound
        assert!(is_dsl_version_supported("1.0.0-0"));
        assert!(is_dsl_version_supported("1.0.0-1"));
    }

    #[test]
    fn test_build_metadata_ignored() {
        assert!(is_dsl_version_supported("1.0.3+build.123"));
        assert!(is_dsl_version_supported("1.0.0-alpha+001"));
        assert!(!is_dsl_version_supported("2.0.0+build"));
    }

    #[test]
    fn test_validate_dsl_version_range_error() {
        let mut result = ValidationResult::new();
        validate_dsl_version_range("0.9.0", &mut result);
        assert!(!result.is_valid());
        let error = &result.errors[0];
        assert_eq!(error.rule, ValidationRule::UnsupportedDslVersion);
        assert_eq!(error.field, "document.dsl");
        assert_eq!(error.path, "");
        assert_eq!(error.type_name, "Workflow");
        assert!(error.message.contains("0.9.0"));
        assert!(error.message.contains(SUPPORTED_DSL_VERSIONS));
    }

    #[test]
    fn test_validate_dsl_version_range_ok() {
        let mut result = ValidationResult::new();
        validate_dsl_version_range("1.0.3", &mut result);
        assert!(result.is_valid());
    }
}
