//! Platform, CPU architecture, and release asset selection.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::provider::ReleaseAsset;

/// Target operating system / runtime platform.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    /// Android (APK/AAB).
    Android,
    /// Apple iOS.
    Ios,
    /// Linux desktop/server.
    Linux,
    /// Apple macOS.
    Macos,
    /// Microsoft Windows.
    Windows,
    /// Custom or future platform identifier.
    Other(String),
}

impl Platform {
    /// Returns the canonical lowercase string identifier for this platform.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Android => "android",
            Self::Ios => "ios",
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Other(s) => s.as_str(),
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Target CPU architecture / ABI.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Architecture {
    /// 64-bit ARM (`arm64-v8a`, `aarch64`).
    Arm64,
    /// 32-bit ARM (`armeabi-v7a`, `armv7`).
    Armv7,
    /// 64-bit x86 (`x86_64`, `amd64`, `x64`).
    X86_64,
    /// 32-bit x86 (`i386`, `i686`, `x86`).
    X86,
    /// Universal / fat / platform-independent package.
    Universal,
    /// Custom or future architecture identifier.
    Other(String),
}

impl Architecture {
    /// Returns the canonical lowercase string identifier for this architecture.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::Arm64 => "arm64",
            Self::Armv7 => "armv7",
            Self::X86_64 => "x86_64",
            Self::X86 => "x86",
            Self::Universal => "universal",
            Self::Other(s) => s.as_str(),
        }
    }

    /// Returns `true` if `candidate` architecture is compatible with `self`.
    #[must_use]
    pub fn is_compatible_with(&self, candidate: &Self) -> bool {
        self == candidate || *candidate == Self::Universal
    }
}

impl fmt::Display for Architecture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Device platform and architecture pair used for asset selection and manifest matching.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PlatformTarget {
    /// Target operating system.
    pub platform: Platform,
    /// Target CPU architecture.
    pub architecture: Architecture,
}

impl PlatformTarget {
    /// Constructs a new [`PlatformTarget`].
    #[must_use]
    pub fn new(platform: Platform, architecture: Architecture) -> Self {
        Self {
            platform,
            architecture,
        }
    }
}

const IGNORED_SIDE_EXTENSIONS: &[&str] = &[
    ".sha256",
    ".sha256sum",
    ".sha512",
    ".md5",
    ".sig",
    ".asc",
    ".minisig",
    ".json",
    ".txt",
    ".md",
    ".yml",
    ".yaml",
];

/// Selects the best matching release asset for `target` without assuming fixed filenames.
///
/// Metadata/checksum/signature sidecar files are ignored. Exact architecture
/// matches are preferred over universal/architecture-neutral packages. Assets
/// that explicitly name a *different* platform or architecture are excluded.
#[must_use]
pub fn select_asset_for_target<'a>(
    assets: &'a [ReleaseAsset],
    target: &PlatformTarget,
) -> Option<&'a ReleaseAsset> {
    let mut best: Option<(i32, &'a ReleaseAsset)> = None;

    for asset in assets {
        let lower = asset.name.to_ascii_lowercase();
        if IGNORED_SIDE_EXTENSIONS
            .iter()
            .any(|ext| lower.ends_with(ext))
        {
            continue;
        }

        let Some(platform_score) = score_platform(&lower, &target.platform) else {
            continue;
        };
        let Some(arch_score) = score_architecture(&lower, &target.architecture) else {
            continue;
        };

        let total = platform_score + arch_score;
        match best {
            None => best = Some((total, asset)),
            Some((best_score, _)) if total > best_score => best = Some((total, asset)),
            _ => {}
        }
    }

    best.map(|(_, asset)| asset)
}

fn score_platform(lower_name: &str, target: &Platform) -> Option<i32> {
    match target {
        Platform::Android => {
            let has_android = lower_name.ends_with(".apk")
                || lower_name.ends_with(".aab")
                || contains_token(lower_name, "android");
            if has_android {
                let ext_bonus = if lower_name.ends_with(".apk") {
                    20
                } else if lower_name.ends_with(".aab") {
                    10
                } else {
                    5
                };
                Some(50 + ext_bonus)
            } else {
                None
            }
        }
        Platform::Ios => {
            let has_ios = lower_name.ends_with(".ipa") || contains_token(lower_name, "ios");
            if has_ios {
                Some(60 + i32::from(lower_name.ends_with(".ipa")) * 10)
            } else {
                None
            }
        }
        Platform::Windows => {
            let has_windows = lower_name.ends_with(".msi")
                || lower_name.ends_with(".exe")
                || contains_token(lower_name, "windows")
                || contains_token(lower_name, "win64")
                || contains_token(lower_name, "win32")
                || contains_token(lower_name, "win");
            if has_windows {
                let bonus = if lower_name.ends_with(".msi") {
                    15
                } else if lower_name.ends_with(".exe") {
                    12
                } else {
                    5
                };
                Some(50 + bonus)
            } else {
                None
            }
        }
        Platform::Macos => {
            let has_macos = lower_name.ends_with(".dmg")
                || lower_name.ends_with(".pkg")
                || contains_token(lower_name, "macos")
                || contains_token(lower_name, "darwin")
                || contains_token(lower_name, "osx");
            if has_macos {
                let bonus = if lower_name.ends_with(".dmg") {
                    15
                } else if lower_name.ends_with(".pkg") {
                    12
                } else {
                    5
                };
                Some(50 + bonus)
            } else {
                None
            }
        }
        Platform::Linux => {
            let has_linux = lower_name.ends_with(".appimage")
                || lower_name.ends_with(".deb")
                || lower_name.ends_with(".rpm")
                || contains_token(lower_name, "linux");
            if has_linux {
                let bonus = if lower_name.ends_with(".appimage") {
                    15
                } else if lower_name.ends_with(".deb") {
                    12
                } else if lower_name.ends_with(".rpm") {
                    10
                } else {
                    5
                };
                Some(50 + bonus)
            } else {
                None
            }
        }
        Platform::Other(custom) => {
            if contains_token(lower_name, &custom.to_ascii_lowercase()) {
                Some(50)
            } else {
                None
            }
        }
    }
}

fn score_architecture(lower_name: &str, target: &Architecture) -> Option<i32> {
    let has_arm64 = contains_token(lower_name, "arm64-v8a")
        || contains_token(lower_name, "arm64")
        || contains_token(lower_name, "aarch64");
    let has_armv7 = contains_token(lower_name, "armeabi-v7a")
        || contains_token(lower_name, "armv7a")
        || contains_token(lower_name, "armv7")
        || contains_token(lower_name, "armhf");
    let has_x86_64 = contains_token(lower_name, "x86_64")
        || contains_token(lower_name, "x86-64")
        || contains_token(lower_name, "amd64")
        || contains_token(lower_name, "win64")
        || contains_token(lower_name, "x64");
    let has_x86 = !has_x86_64
        && (contains_token(lower_name, "x86")
            || contains_token(lower_name, "i686")
            || contains_token(lower_name, "i386")
            || contains_token(lower_name, "win32"));
    let has_universal = contains_token(lower_name, "universal")
        || contains_token(lower_name, "all")
        || contains_token(lower_name, "fat");

    let any_specific = has_arm64 || has_armv7 || has_x86_64 || has_x86;

    match target {
        Architecture::Arm64 => {
            if has_arm64 {
                Some(40)
            } else if has_universal {
                Some(20)
            } else if !any_specific {
                Some(10)
            } else {
                None
            }
        }
        Architecture::Armv7 => {
            if has_armv7 {
                Some(40)
            } else if has_universal {
                Some(20)
            } else if !any_specific {
                Some(10)
            } else {
                None
            }
        }
        Architecture::X86_64 => {
            if has_x86_64 {
                Some(40)
            } else if has_universal {
                Some(20)
            } else if !any_specific {
                Some(10)
            } else {
                None
            }
        }
        Architecture::X86 => {
            if has_x86 {
                Some(40)
            } else if has_universal {
                Some(20)
            } else if !any_specific {
                Some(10)
            } else {
                None
            }
        }
        Architecture::Universal => {
            if has_universal {
                Some(40)
            } else if !any_specific {
                Some(25)
            } else {
                None
            }
        }
        Architecture::Other(custom) => {
            if contains_token(lower_name, &custom.to_ascii_lowercase()) {
                Some(40)
            } else if has_universal {
                Some(20)
            } else if !any_specific {
                Some(10)
            } else {
                None
            }
        }
    }
}

/// Checks whether `needle` appears as a delimiter-bounded token inside `haystack`.
fn contains_token(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        let abs_start = start + pos;
        let abs_end = abs_start + needle.len();
        let before_ok =
            abs_start == 0 || !haystack.as_bytes()[abs_start - 1].is_ascii_alphanumeric();
        let after_ok =
            abs_end == haystack.len() || !haystack.as_bytes()[abs_end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            return true;
        }
        let step = haystack[abs_start..]
            .chars()
            .next()
            .map_or(1, char::len_utf8);
        start = abs_start + step;
    }
    false
}
