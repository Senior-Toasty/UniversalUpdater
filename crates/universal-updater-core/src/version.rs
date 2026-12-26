//! Strict semantic version parsing and comparison.
//!
//! Supports standard 3-part SemVer (`1.2.3`) as well as 4-part numeric versions
//! (`1.9.9.1`), prerelease identifiers (`2.0.0-beta.1`), and build metadata
//! (`1.0.0+build.42`). Version comparisons are strictly numerical and follow
//! SemVer 2.0.0 precedence rules.

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::{Result, UpdaterError};

/// Maximum allowed length in bytes for a semantic version string.
pub const MAX_VERSION_LEN: usize = 256;

/// A single dot-separated prerelease identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PrereleaseId {
    /// Purely numeric identifier (compared numerically).
    Numeric(u64),
    /// Alphanumeric or hyphenated identifier (compared in ASCII lexical order).
    AlphaNumeric(String),
}

impl Ord for PrereleaseId {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for PrereleaseId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Numeric(n) => write!(f, "{n}"),
            Self::AlphaNumeric(s) => f.write_str(s),
        }
    }
}

/// Parsed semantic version supporting 3-part and optional 4-part numeric cores.
#[derive(Debug, Clone, Eq)]
pub struct Version {
    /// Major version component.
    pub major: u64,
    /// Minor version component.
    pub minor: u64,
    /// Patch version component.
    pub patch: u64,
    /// Optional 4th numeric revision component (e.g., `1.9.9.1`).
    /// Treated as `0` when comparing against a 3-part version.
    pub revision: Option<u64>,
    /// Optional dot-separated prerelease identifiers.
    pub prerelease: Vec<PrereleaseId>,
    /// Optional build metadata identifiers (ignored during precedence comparison).
    pub build: Vec<String>,
}

impl Version {
    /// Creates a new stable 3-part version.
    #[must_use]
    pub fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self {
            major,
            minor,
            patch,
            revision: None,
            prerelease: Vec::new(),
            build: Vec::new(),
        }
    }

    /// Parses a strict version string without a leading `v` prefix or surrounding whitespace.
    pub fn parse(input: &str) -> Result<Self> {
        if input.is_empty() {
            return Err(UpdaterError::InvalidVersion("version is empty".to_owned()));
        }
        if input.len() > MAX_VERSION_LEN {
            return Err(UpdaterError::InvalidVersion(format!(
                "version exceeds {MAX_VERSION_LEN} bytes"
            )));
        }
        if input.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(UpdaterError::InvalidVersion(
                "malformed version string".to_owned(),
            ));
        }
        if input.starts_with('v') || input.starts_with('V') {
            return Err(UpdaterError::InvalidVersion(format!(
                "leading 'v' is not allowed in strict version '{input}'"
            )));
        }
        Self::parse_core(input)
    }

    /// Parses a release tag, permitting a single optional leading `v` or `V`.
    pub fn parse_tag(tag: &str) -> Result<Self> {
        let trimmed = tag.trim();
        let without_prefix = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        Self::parse_core(without_prefix)
    }

    /// Returns `true` if this version has prerelease identifiers.
    #[must_use]
    pub fn is_prerelease(&self) -> bool {
        !self.prerelease.is_empty()
    }

    /// Returns `true` if this version is a stable release (no prerelease tag).
    #[must_use]
    pub fn is_stable(&self) -> bool {
        self.prerelease.is_empty()
    }

    /// Returns `true` if `self` is strictly newer than `other`.
    #[must_use]
    pub fn is_newer_than(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Greater
    }

    /// Returns `true` if installing `self` over `current` would be a downgrade.
    #[must_use]
    pub fn is_downgrade_from(&self, current: &Self) -> bool {
        self.cmp(current) == Ordering::Less
    }

    fn parse_core(input: &str) -> Result<Self> {
        if input.len() > MAX_VERSION_LEN {
            return Err(UpdaterError::InvalidVersion(format!(
                "version exceeds {MAX_VERSION_LEN} bytes"
            )));
        }
        if input.is_empty() || input.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(UpdaterError::InvalidVersion(
                "malformed version string".to_owned(),
            ));
        }

        // Split build metadata first (at most one '+').
        let (before_build, build_str) = match input.split_once('+') {
            Some((left, right)) => {
                if right.is_empty() || right.contains('+') {
                    return Err(UpdaterError::InvalidVersion(format!(
                        "invalid build metadata in '{input}'"
                    )));
                }
                (left, Some(right))
            }
            None => (input, None),
        };

        // Split prerelease suffix (first '-').
        let (core_str, pre_str) = match before_build.split_once('-') {
            Some((left, right)) => {
                if right.is_empty() {
                    return Err(UpdaterError::InvalidVersion(format!(
                        "empty prerelease in '{input}'"
                    )));
                }
                (left, Some(right))
            }
            None => (before_build, None),
        };

        // Parse 3 or 4 numeric core segments.
        let core_parts: Vec<&str> = core_str.split('.').collect();
        if core_parts.len() != 3 && core_parts.len() != 4 {
            return Err(UpdaterError::InvalidVersion(format!(
                "expected 3 or 4 numeric components in '{input}'"
            )));
        }

        let major = parse_numeric_segment(core_parts[0], input)?;
        let minor = parse_numeric_segment(core_parts[1], input)?;
        let patch = parse_numeric_segment(core_parts[2], input)?;
        let revision = if core_parts.len() == 4 {
            Some(parse_numeric_segment(core_parts[3], input)?)
        } else {
            None
        };

        let prerelease = match pre_str {
            Some(s) => parse_prerelease(s, input)?,
            None => Vec::new(),
        };

        let build = match build_str {
            Some(s) => parse_build_metadata(s, input)?,
            None => Vec::new(),
        };

        Ok(Self {
            major,
            minor,
            patch,
            revision,
            prerelease,
            build,
        })
    }

    fn precedence_tuple(&self) -> (u64, u64, u64, u64) {
        (
            self.major,
            self.minor,
            self.patch,
            self.revision.unwrap_or(0),
        )
    }
}

fn parse_numeric_segment(segment: &str, full: &str) -> Result<u64> {
    if segment.is_empty() {
        return Err(UpdaterError::InvalidVersion(format!(
            "empty numeric component in '{full}'"
        )));
    }
    if !segment.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UpdaterError::InvalidVersion(format!(
            "non-numeric component '{segment}' in '{full}'"
        )));
    }
    if segment.len() > 1 && segment.starts_with('0') {
        return Err(UpdaterError::InvalidVersion(format!(
            "leading zero in numeric component '{segment}' in '{full}'"
        )));
    }
    segment.parse::<u64>().map_err(|_| {
        UpdaterError::InvalidVersion(format!("numeric overflow in '{segment}' of '{full}'"))
    })
}

fn is_valid_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn parse_prerelease(raw: &str, full: &str) -> Result<Vec<PrereleaseId>> {
    let mut ids = Vec::new();
    for part in raw.split('.') {
        if part.is_empty() || !part.bytes().all(is_valid_ident_char) {
            return Err(UpdaterError::InvalidVersion(format!(
                "invalid prerelease identifier '{part}' in '{full}'"
            )));
        }
        if part.bytes().all(|b| b.is_ascii_digit()) {
            if part.len() > 1 && part.starts_with('0') {
                return Err(UpdaterError::InvalidVersion(format!(
                    "leading zero in numeric prerelease identifier '{part}' in '{full}'"
                )));
            }
            let num = part.parse::<u64>().map_err(|_| {
                UpdaterError::InvalidVersion(format!(
                    "numeric overflow in prerelease '{part}' of '{full}'"
                ))
            })?;
            ids.push(PrereleaseId::Numeric(num));
        } else {
            ids.push(PrereleaseId::AlphaNumeric(part.to_owned()));
        }
    }
    Ok(ids)
}

fn parse_build_metadata(raw: &str, full: &str) -> Result<Vec<String>> {
    let mut ids = Vec::new();
    for part in raw.split('.') {
        if part.is_empty() || !part.bytes().all(is_valid_ident_char) {
            return Err(UpdaterError::InvalidVersion(format!(
                "invalid build metadata identifier '{part}' in '{full}'"
            )));
        }
        ids.push(part.to_owned());
    }
    Ok(ids)
}

impl PartialEq for Version {
    /// Equality follows SemVer 2.0.0 precedence: build metadata is ignored and
    /// an omitted 4th revision equals `0`.
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl std::hash::Hash for Version {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.precedence_tuple().hash(state);
        self.prerelease.hash(state);
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        let core_cmp = self.precedence_tuple().cmp(&other.precedence_tuple());
        if core_cmp != Ordering::Equal {
            return core_cmp;
        }

        // Per SemVer 2.0.0 section 11: a version with a prerelease tag has lower
        // precedence than a normal version with the same core tuple.
        match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => {
                for (a, b) in self.prerelease.iter().zip(other.prerelease.iter()) {
                    let ord = a.cmp(b);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                }
                self.prerelease.len().cmp(&other.prerelease.len())
            }
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(rev) = self.revision {
            write!(f, ".{rev}")?;
        }
        if !self.prerelease.is_empty() {
            f.write_str("-")?;
            for (i, id) in self.prerelease.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                write!(f, "{id}")?;
            }
        }
        if !self.build.is_empty() {
            f.write_str("+")?;
            for (i, id) in self.build.iter().enumerate() {
                if i > 0 {
                    f.write_str(".")?;
                }
                f.write_str(id)?;
            }
        }
        Ok(())
    }
}

impl FromStr for Version {
    type Err = UpdaterError;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(&s).map_err(serde::de::Error::custom)
    }
}
