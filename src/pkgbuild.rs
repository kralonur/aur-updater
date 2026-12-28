use std::{fs, io, ops::Range, path::Path, path::PathBuf};

use regex::Regex;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to read PKGBUILD {path}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("failed to write PKGBUILD {path}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },

    #[error("PKGBUILD does not contain pkgver=")]
    MissingPkgver,

    #[error(
        "invalid pkgver {version:?}: expected a nonempty literal containing only ASCII letters, digits, '.', '_' or '+'"
    )]
    InvalidPkgver { version: String },

    #[error("PKGBUILD does not contain pkgrel=")]
    MissingPkgrel,

    #[error("failed to compile internal regex")]
    Regex {
        #[source]
        source: regex::Error,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkgbuild {
    contents: String,
    pkgver: Range<usize>,
}

impl Pkgbuild {
    pub fn read(path: &Path) -> Result<Self> {
        let contents = fs::read_to_string(path).map_err(|source| Error::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(contents)
    }

    pub fn parse(contents: String) -> Result<Self> {
        let pkgver = current_pkgver(&contents)?;
        Ok(Self { contents, pkgver })
    }

    pub fn pkgver(&self) -> &str {
        &self.contents[self.pkgver.clone()]
    }

    pub fn with_version(&self, version: &str, reset_pkgrel: bool) -> Result<String> {
        validate_pkgver(version)?;
        let mut updated = self.contents.clone();
        updated.replace_range(self.pkgver.clone(), version);

        if reset_pkgrel {
            let pkgrel_re =
                Regex::new(r"(?m)^pkgrel=.*$").map_err(|source| Error::Regex { source })?;
            if !pkgrel_re.is_match(&updated) {
                return Err(Error::MissingPkgrel);
            }
            updated = pkgrel_re.replace(&updated, "pkgrel=1").to_string();
        }

        Ok(updated)
    }

    pub fn write_updated(path: &Path, version: &str, reset_pkgrel: bool) -> Result<()> {
        let pkgbuild = Self::read(path)?;
        let updated = pkgbuild.with_version(version, reset_pkgrel)?;
        Self::write(path, &updated)
    }

    pub(crate) fn write(path: &Path, contents: &str) -> Result<()> {
        fs::write(path, contents).map_err(|source| Error::Write {
            path: path.to_owned(),
            source,
        })
    }
}

// PKGBUILD is shell code. Only accept literal versions safe to write unquoted.
pub(crate) fn validate_pkgver(version: &str) -> Result<()> {
    if version.is_empty()
        || !version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'+'))
    {
        return Err(Error::InvalidPkgver {
            version: version.to_owned(),
        });
    }
    Ok(())
}

fn current_pkgver(contents: &str) -> Result<Range<usize>> {
    let re = Regex::new(r"(?m)^pkgver=(?P<value>.*?)(?:[ \t]+#.*)?[ \t]*\r?$")
        .map_err(|source| Error::Regex { source })?;
    let captures = re.captures(contents).ok_or(Error::MissingPkgver)?;
    let mut range = captures.name("value").unwrap().range();
    let raw = &contents[range.clone()];
    if let Some(quote @ ('\'' | '"')) = raw.chars().next()
        && raw.len() >= 2
        && raw.ends_with(quote)
    {
        range.start += 1;
        range.end -= 1;
    }
    validate_pkgver(&contents[range.clone()])?;
    Ok(range)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_updates_pkgver_and_pkgrel() {
        let pkgbuild = Pkgbuild::parse(
            r#"
pkgname=demo
pkgver=1.0.0
pkgrel=7
"#
            .trim_start()
            .to_owned(),
        )
        .unwrap();

        assert_eq!(pkgbuild.pkgver(), "1.0.0");
        assert_eq!(
            pkgbuild.with_version("1.2.3", true).unwrap(),
            "pkgname=demo\npkgver=1.2.3\npkgrel=1\n"
        );
    }

    #[test]
    fn compares_literal_versions_without_quotes_or_comments() {
        for quote in ["'", "\"", ""] {
            let original = format!("pkgver={quote}1.2{quote}  # stable\n");
            let pkgbuild = Pkgbuild::parse(original.clone()).unwrap();
            assert_eq!(pkgbuild.pkgver(), "1.2");
            assert_eq!(
                pkgbuild.with_version("2.0_rc1+build", false).unwrap(),
                original.replace("1.2", "2.0_rc1+build")
            );
        }
    }

    #[test]
    fn rejects_invalid_or_nonliteral_pkgver() {
        let pkgbuild = Pkgbuild::parse("pkgver=1\n".to_owned()).unwrap();
        for version in [
            "",
            "1 2",
            "1/2",
            "1:2",
            "1-2",
            "1\n2",
            "é",
            "$value",
            "$(date)",
            "{unknown}",
            "1;2",
        ] {
            assert!(
                matches!(
                    pkgbuild.with_version(version, false),
                    Err(Error::InvalidPkgver { .. })
                ),
                "{version:?}"
            );
        }
        assert!(matches!(
            Pkgbuild::parse("pkgver=$base\n".to_owned()),
            Err(Error::InvalidPkgver { .. })
        ));
    }

    #[test]
    fn leaves_pkgrel_when_not_resetting() {
        let pkgbuild = Pkgbuild::parse("pkgver=1\npkgrel=4\n".to_owned()).unwrap();
        assert_eq!(
            pkgbuild.with_version("2", false).unwrap(),
            "pkgver=2\npkgrel=4\n"
        );
    }
}
