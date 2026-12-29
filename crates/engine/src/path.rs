use crate::{Error, ErrorCode, Result};
use serde::{Deserialize, Serialize};
use std::fmt;

/// A path inside a volume: names separated by `/`, never absolute, never `.` or `..`.
/// The empty path is the root of the volume. This is what keeps every operation inside
/// the location the user picked.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RelPath(String);

impl RelPath {
    pub fn root() -> Self {
        Self::default()
    }
    pub fn parse(s: &str) -> Result<Self> {
        if s.is_empty() {
            return Ok(Self::root());
        }
        for name in s.split('/') {
            check_component(name)?;
        }
        Ok(Self(s.to_owned()))
    }
    /// Adds one name read from a volume or typed by the user.
    pub fn join(&self, name: &str) -> Result<Self> {
        check_component(name)?;
        Ok(if self.is_root() { Self(name.to_owned()) } else { Self(format!("{}/{name}", self.0)) })
    }
    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn components(&self) -> impl DoubleEndedIterator<Item = &str> {
        self.0.split('/').filter(|c| !c.is_empty())
    }
    pub fn file_name(&self) -> Option<&str> {
        self.components().next_back()
    }
    pub fn parent(&self) -> Option<Self> {
        if self.is_root() {
            return None;
        }
        Some(Self(self.0.rsplit_once('/').map(|(p, _)| p.to_owned()).unwrap_or_default()))
    }
    /// True if `self` is `other` or lies under it.
    pub fn is_within(&self, other: &Self) -> bool {
        other.is_root() || self.0 == other.0 || self.0.strip_prefix(&other.0).is_some_and(|r| r.starts_with('/'))
    }
}

fn check_component(name: &str) -> Result<()> {
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\0']) {
        return Err(Error::new(ErrorCode::InvalidName, format!("invalid name {name:?}")));
    }
    Ok(())
}

/// Checks a name typed by the user, for a target that follows the Windows rules (a
/// Windows disk or any SMB share) or not. Never applied to names that already exist.
pub fn check_new_name(name: &str, windows_rules: bool) -> Result<()> {
    check_component(name)?;
    if name.len() > 255 {
        return Err(Error::new(ErrorCode::InvalidName, "name too long"));
    }
    if windows_rules {
        let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4
                && (stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.as_bytes()[3].is_ascii_digit());
        if reserved || name.ends_with([' ', '.']) || name.chars().any(|c| c < ' ' || r#"<>:"\|?*"#.contains(c)) {
            return Err(Error::new(ErrorCode::InvalidName, format!("{name:?} is not allowed here")));
        }
    }
    Ok(())
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl TryFrom<String> for RelPath {
    type Error = Error;
    fn try_from(s: String) -> Result<Self> {
        Self::parse(&s)
    }
}
impl From<RelPath> for String {
    fn from(p: RelPath) -> String {
        p.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_leaves_the_volume() {
        for bad in ["..", "a/../b", "/etc", "a//b", "a/", "."] {
            assert!(RelPath::parse(bad).is_err(), "{bad}");
        }
        assert!(RelPath::root().join("a/b").is_err());
    }

    #[test]
    fn within_compares_whole_names() {
        let p = |s| RelPath::parse(s).unwrap();
        assert!(p("photos/2019").is_within(&p("photos")));
        assert!(!p("photos-old").is_within(&p("photos")));
    }

    #[test]
    fn windows_names() {
        for bad in ["con", "NUL.txt", "a:b", "fin.", "com1"] {
            assert!(check_new_name(bad, true).is_err(), "{bad}");
        }
        assert!(check_new_name("a:b", false).is_ok());
        assert!(check_new_name("été 🙂.txt", true).is_ok());
    }
}
