use std::env;

use reqwest::{
    Url,
    blocking::Client,
    header::{AUTHORIZATION, HeaderMap, HeaderValue, LINK},
};
use serde::Deserialize;

use crate::config::PackageConfig;

use super::{Error, Result, normalize_version};

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    draft: bool,
}

pub fn latest_release_version(http: &Client, package: &PackageConfig) -> Result<String> {
    let repo = package
        .repo
        .as_deref()
        .ok_or_else(|| Error::MissingGithubRepo {
            package: package.name.clone(),
        })?;
    let headers = auth_headers()?;
    find_version(package, |page| {
        let response = http
            .get(format!(
                "https://api.github.com/repos/{repo}/releases?page={page}"
            ))
            .headers(headers.clone())
            .send()
            .and_then(|response| response.error_for_status())
            .map_err(|source| Error::GithubRequest {
                package: package.name.clone(),
                source,
            })?;
        let next = next_page(response.headers());
        let releases = response.json().map_err(|source| Error::GithubResponse {
            package: package.name.clone(),
            source,
        })?;
        Ok((releases, next))
    })
}

fn find_version(
    package: &PackageConfig,
    mut fetch: impl FnMut(u32) -> Result<(Vec<Release>, Option<u32>)>,
) -> Result<String> {
    let mut page = 1;
    loop {
        let (releases, next) = fetch(page)?;
        if let Some(release) = select_release(&releases, &package.exclude_tags) {
            return Ok(normalize_version(
                &release.tag_name,
                &package.strip_prefixes,
            ));
        }
        let Some(next) = next.filter(|&next| next > page) else {
            return Err(Error::NoSuitableGithubRelease {
                package: package.name.clone(),
            });
        };
        page = next;
    }
}

// Reuse only the page number, never the link target, for authenticated requests.
fn next_page(headers: &HeaderMap) -> Option<u32> {
    headers
        .get_all(LINK)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|links| links.split(','))
        .find_map(|link| {
            let (target, params) = link.split_once(';')?;
            if !params.split(';').any(|p| p.trim() == r#"rel="next""#) {
                return None;
            }
            let url = Url::parse(target.trim().strip_prefix('<')?.strip_suffix('>')?).ok()?;
            let (_, page) = url.query_pairs().find(|(key, _)| key == "page")?;
            page.parse().ok()
        })
}

fn auth_headers() -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    if let Ok(token) = env::var("GITHUB_TOKEN")
        && !token.trim().is_empty()
    {
        let value = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|source| Error::InvalidGithubToken { source })?;
        headers.insert(AUTHORIZATION, value);
    }
    Ok(headers)
}

fn select_release<'a>(releases: &'a [Release], exclude_tags: &[String]) -> Option<&'a Release> {
    releases.iter().find(|release| {
        !release.draft
            && !release.prerelease
            && !exclude_tags
                .iter()
                .any(|exclude| release.tag_name.contains(exclude))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package() -> PackageConfig {
        toml::from_str(
            r#"
            name = "demo"
            path = "demo"
            source = "github_release"
            repo = "owner/project"
            exclude_tags = ["nightly"]
            strip_prefixes = ["rust-v"]
            "#,
        )
        .unwrap()
    }

    #[test]
    fn follows_next_link_only_until_a_release_matches() {
        let mut headers = HeaderMap::new();
        headers.append(
            LINK,
            HeaderValue::from_static(
                r#"<https://api.github.com/repositories/42/releases?page=9>; rel="last""#,
            ),
        );
        headers.append(
            LINK,
            HeaderValue::from_static(concat!(
                r#"<https://api.github.com/repositories/42/releases?per_page=30&page=2>; rel="next", "#,
                r#"<https://api.github.com/repositories/42/releases?page=1>; rel="first""#,
            )),
        );
        let mut requested = Vec::new();
        let version = find_version(&package(), |page| {
            requested.push(page);
            let (body, next) = match page {
                1 => (
                    r#"[{"tag_name":"nightly"},{"tag_name":"rc","prerelease":true}]"#,
                    next_page(&headers),
                ),
                2 => (
                    r#"[{"tag_name":"draft","draft":true},{"tag_name":"rust-v1.2-3"}]"#,
                    Some(3),
                ),
                _ => panic!("unexpected page {page}"),
            };
            Ok((serde_json::from_str(body).unwrap(), next))
        })
        .unwrap();
        assert_eq!(requested, [1, 2]);
        assert_eq!(version, "1.2_3");
    }

    #[test]
    fn stops_when_no_next_page_or_no_forward_progress() {
        let mut headers = HeaderMap::new();
        headers.insert(
            LINK,
            HeaderValue::from_static(
                r#"<https://api.github.com/repositories/42/releases?page=1>; rel="prev""#,
            ),
        );
        assert_eq!(next_page(&headers), None);
        for last_link in [None, Some(2), Some(1)] {
            let mut requested = Vec::new();
            let result = find_version(&package(), |page| {
                requested.push(page);
                assert!(requested.len() <= 2);
                let next = if page == 1 { Some(2) } else { last_link };
                Ok((
                    serde_json::from_str(r#"[{"tag_name":"nightly"}]"#).unwrap(),
                    next,
                ))
            });
            assert_eq!(requested, [1, 2]);
            assert!(matches!(result, Err(Error::NoSuitableGithubRelease { .. })));
        }
    }

    #[test]
    fn skips_drafts_prereleases_and_excluded_tags() {
        let releases: Vec<Release> = serde_json::from_str(
            r#"
            [
              {"tag_name": "rust-v1.3.0-nightly", "draft": false, "prerelease": false},
              {"tag_name": "rust-v1.2.0", "draft": false, "prerelease": true},
              {"tag_name": "rust-v1.1.0", "draft": true, "prerelease": false},
              {"tag_name": "rust-v1.0.0", "draft": false, "prerelease": false}
            ]
            "#,
        )
        .unwrap();

        let exclude_tags = vec!["nightly".to_owned()];
        let selected = select_release(&releases, &exclude_tags).unwrap();

        assert_eq!(selected.tag_name, "rust-v1.0.0");
    }
}
