use std::cmp::Ordering;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::updates::{HttpGetResponse, https_get_json, open_external_https_url};

pub const GITHUB_API_HOST: &str = "api.github.com";
pub const GITHUB_LATEST_RELEASE_PATH: &str = "/repos/luminsdev/caliber/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/luminsdev/caliber/releases";
const RELEASES_PAGE_PREFIX: &str = "https://github.com/luminsdev/caliber/releases/";
const MAX_RELEASE_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_RELEASE_URL_LEN: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateCheckStatus {
    UpToDate,
    UpdateAvailable,
    Ahead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckResult {
    pub status: UpdateCheckStatus,
    pub current_version: String,
    pub latest_version: String,
    pub release_name: Option<String>,
    pub release_url: String,
    pub published_at: Option<String>,
    pub checked_at: String,
}

#[derive(Debug, Deserialize)]
struct GithubReleasePayload {
    tag_name: String,
    name: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PrereleaseIdent {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PrereleaseIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PrereleaseIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<PrereleaseIdent>,
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let without_build = without_v
            .split_once('+')
            .map_or(without_v, |(before, build)| {
                if build.is_empty()
                    || !build.split('.').all(|part| {
                        !part.is_empty()
                            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    })
                {
                    return "";
                }
                before
            });
        if without_build.is_empty() {
            return None;
        }

        let (core, pre_str) = match without_build.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (without_build, None),
        };

        let mut core_parts = core.split('.');
        let major = parse_numeric_core(core_parts.next()?)?;
        let minor = parse_numeric_core(core_parts.next()?)?;
        let patch = parse_numeric_core(core_parts.next()?)?;
        if core_parts.next().is_some() {
            return None;
        }

        let prerelease = match pre_str {
            None => Vec::new(),
            Some("") => return None,
            Some(pre) => {
                let mut idents = Vec::new();
                for part in pre.split('.') {
                    if part.is_empty()
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return None;
                    }
                    if part.bytes().all(|b| b.is_ascii_digit()) {
                        let num = parse_numeric_core(part)?;
                        idents.push(PrereleaseIdent::Numeric(num));
                    } else {
                        idents.push(PrereleaseIdent::AlphaNumeric(part.to_string()));
                    }
                }
                idents
            }
        };

        Some(Self {
            major,
            minor,
            patch,
            prerelease,
        })
    }

    fn canonical(&self) -> String {
        let base = format!("{}.{}.{}", self.major, self.minor, self.patch);
        if self.prerelease.is_empty() {
            return base;
        }
        let pre = self
            .prerelease
            .iter()
            .map(|ident| match ident {
                PrereleaseIdent::Numeric(n) => n.to_string(),
                PrereleaseIdent::AlphaNumeric(s) => s.clone(),
            })
            .collect::<Vec<_>>()
            .join(".");
        format!("{base}-{pre}")
    }
}

fn parse_numeric_core(part: &str) -> Option<u64> {
    if part.is_empty()
        || !part.bytes().all(|b| b.is_ascii_digit())
        || (part.len() > 1 && part.starts_with('0'))
    {
        return None;
    }
    part.parse::<u64>().ok()
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(
                || match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                    (true, true) => Ordering::Equal,
                    (true, false) => Ordering::Greater,
                    (false, true) => Ordering::Less,
                    (false, false) => self.prerelease.cmp(&other.prerelease),
                },
            )
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Validates that a release URL points strictly to Caliber's GitHub Releases page.
pub fn validate_release_url(raw: &str) -> Result<String, AppError> {
    if raw.is_empty() || raw.len() > MAX_RELEASE_URL_LEN {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Invalid GitHub Releases URL.",
        ));
    }

    if raw != RELEASES_PAGE_URL && !raw.starts_with(RELEASES_PAGE_PREFIX) {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Only Caliber GitHub Releases URLs may be opened.",
        ));
    }

    if raw.contains("..")
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/".contains(&b))
    {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "GitHub Releases URL contains disallowed characters.",
        ));
    }

    Ok(raw.to_string())
}

pub(crate) trait ReleaseClient {
    fn fetch_latest_release(&self, user_agent: &str) -> Result<HttpGetResponse, AppError>;
}

struct WinHttpReleaseClient;

impl ReleaseClient for WinHttpReleaseClient {
    fn fetch_latest_release(&self, user_agent: &str) -> Result<HttpGetResponse, AppError> {
        https_get_json(
            GITHUB_API_HOST,
            GITHUB_LATEST_RELEASE_PATH,
            user_agent,
            MAX_RELEASE_RESPONSE_BYTES,
        )
    }
}

pub(crate) fn check_for_updates_with(
    current_version: &str,
    client: &dyn ReleaseClient,
) -> Result<UpdateCheckResult, AppError> {
    let current = SemVer::parse(current_version).ok_or_else(|| {
        AppError::internal(
            ErrorCode::Internal,
            "Current application version is not valid SemVer.",
        )
        .with_detail(current_version.to_string())
    })?;

    let user_agent = format!("Caliber/{current_version}");
    let response = client.fetch_latest_release(&user_agent)?;

    match response.status_code {
        200 => {}
        404 => {
            return Err(AppError::unavailable(
                "No published Caliber releases were found on GitHub.",
            ));
        }
        403 | 429 => {
            return Err(AppError::unavailable(
                "GitHub API rate limit reached. Try again later or open the Releases page directly.",
            )
            .with_detail(format!("http_status={}", response.status_code)));
        }
        status => {
            return Err(AppError::unavailable(format!(
                "GitHub Releases returned HTTP {status}."
            )));
        }
    }

    let payload: GithubReleasePayload = serde_json::from_slice(&response.body).map_err(|err| {
        AppError::unavailable("GitHub Releases returned an unexpected response payload.")
            .with_detail(err.to_string())
    })?;

    if payload.draft.unwrap_or(false) || payload.prerelease.unwrap_or(false) {
        return Err(AppError::unavailable(
            "Latest GitHub release entry is a draft or prerelease.",
        ));
    }

    let raw_tag = payload.tag_name.trim();
    let latest = SemVer::parse(raw_tag).ok_or_else(|| {
        AppError::unavailable("GitHub release tag is not a valid semantic version.")
            .with_detail(raw_tag.to_string())
    })?;

    let status = match latest.cmp(&current) {
        Ordering::Greater => UpdateCheckStatus::UpdateAvailable,
        Ordering::Equal => UpdateCheckStatus::UpToDate,
        Ordering::Less => UpdateCheckStatus::Ahead,
    };

    let release_url = payload
        .html_url
        .as_deref()
        .and_then(|url| validate_release_url(url).ok())
        .unwrap_or_else(|| RELEASES_PAGE_URL.to_string());

    let release_name = payload
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| {
            !name.is_empty() && *name != raw_tag && *name != format!("Caliber {raw_tag}")
        })
        .map(ToString::to_string);

    let published_at = payload
        .published_at
        .as_deref()
        .map(str::trim)
        .filter(|ts| !ts.is_empty())
        .map(ToString::to_string);

    Ok(UpdateCheckResult {
        status,
        current_version: current.canonical(),
        latest_version: latest.canonical(),
        release_name,
        release_url,
        published_at,
        checked_at: Timestamp::now().to_string(),
    })
}

/// Checks GitHub Releases once on explicit user action. Never called automatically.
pub fn check_for_updates() -> Result<UpdateCheckResult, AppError> {
    check_for_updates_with(env!("CARGO_PKG_VERSION"), &WinHttpReleaseClient)
}

/// Opens either a validated release URL or the canonical Caliber Releases page.
pub fn open_release_page(url: Option<&str>) -> Result<(), AppError> {
    let target = validate_release_url(url.unwrap_or(RELEASES_PAGE_URL))?;
    open_external_https_url(&target)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockReleaseClient {
        result: Result<HttpGetResponse, AppError>,
    }

    impl MockReleaseClient {
        fn json(status_code: u16, body: &str) -> Self {
            Self {
                result: Ok(HttpGetResponse {
                    status_code,
                    body: body.as_bytes().to_vec(),
                }),
            }
        }

        fn err(err: AppError) -> Self {
            Self { result: Err(err) }
        }
    }

    impl ReleaseClient for MockReleaseClient {
        fn fetch_latest_release(&self, _user_agent: &str) -> Result<HttpGetResponse, AppError> {
            self.result.clone()
        }
    }

    #[test]
    fn semver_parsing_and_ordering_follow_semver_rules() {
        assert_eq!(SemVer::parse("v1.0.0").unwrap().canonical(), "1.0.0");
        assert_eq!(
            SemVer::parse("V1.2.3+build.4").unwrap().canonical(),
            "1.2.3"
        );
        assert_eq!(
            SemVer::parse("1.2.3-beta.10").unwrap().canonical(),
            "1.2.3-beta.10"
        );
        assert_eq!(SemVer::parse("1.0.0-0").unwrap().canonical(), "1.0.0-0");
        assert_eq!(SemVer::parse("1.0.0-01a").unwrap().canonical(), "1.0.0-01a");

        assert!(SemVer::parse("1.1.0") > SemVer::parse("1.0.9"));
        assert!(SemVer::parse("1.0.0") > SemVer::parse("1.0.0-rc.1"));
        assert!(SemVer::parse("1.0.0-alpha.10") > SemVer::parse("1.0.0-alpha.2"));
        assert!(SemVer::parse("1.0.0-alpha.beta") > SemVer::parse("1.0.0-alpha.1"));
        assert_eq!(
            SemVer::parse("1.0.0+abc").cmp(&SemVer::parse("1.0.0+xyz")),
            Ordering::Equal
        );

        for invalid in [
            "",
            "1.0",
            "1.0.0.0",
            "v1.x.0",
            "1.0.0-",
            "1.0.0-alpha..1",
            "1.0.0+",
            "1.0.0+bad space",
            "01.0.0",
            "1.01.0",
            "1.0.01",
            "1.0.0-01",
        ] {
            assert!(
                SemVer::parse(invalid).is_none(),
                "expected invalid semver: {invalid:?}"
            );
        }
    }

    #[test]
    fn validate_release_url_enforces_strict_caliber_releases_allowlist() {
        assert_eq!(
            validate_release_url(RELEASES_PAGE_URL).unwrap(),
            RELEASES_PAGE_URL
        );
        assert_eq!(
            validate_release_url("https://github.com/luminsdev/caliber/releases/tag/v1.1.0")
                .unwrap(),
            "https://github.com/luminsdev/caliber/releases/tag/v1.1.0"
        );

        for rejected in [
            "",
            "http://github.com/luminsdev/caliber/releases",
            "https://github.com/evil/caliber/releases",
            "https://github.com/luminsdev/caliber/releases-evil",
            "https://github.com/luminsdev/caliber/releases/tag/v1.0.0?foo=bar",
            "https://github.com/luminsdev/caliber/releases/tag/v1.0.0#frag",
            "https://github.com/luminsdev/caliber/releases/../../settings",
            "https://github.com/luminsdev/caliber/releases/%2e%2e/settings",
            "https://github.com/luminsdev/caliber/releases/tag/v1.0.0\r\n",
            "javascript:alert(1)",
        ] {
            assert!(
                validate_release_url(rejected).is_err(),
                "expected rejected URL: {rejected:?}"
            );
        }
    }

    #[test]
    fn check_for_updates_detects_update_available_up_to_date_and_ahead() {
        let newer = MockReleaseClient::json(
            200,
            r#"{
              "tag_name": "v1.1.0",
              "name": "Manual Updates & Polish",
              "html_url": "https://github.com/luminsdev/caliber/releases/tag/v1.1.0",
              "published_at": "2026-12-20T08:00:00Z",
              "draft": false,
              "prerelease": false
            }"#,
        );
        let result = check_for_updates_with("1.0.0", &newer).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::UpdateAvailable);
        assert_eq!(result.current_version, "1.0.0");
        assert_eq!(result.latest_version, "1.1.0");
        assert_eq!(
            result.release_name.as_deref(),
            Some("Manual Updates & Polish")
        );
        assert_eq!(
            result.release_url,
            "https://github.com/luminsdev/caliber/releases/tag/v1.1.0"
        );
        assert_eq!(result.published_at.as_deref(), Some("2026-12-20T08:00:00Z"));
        assert!(!result.checked_at.is_empty());

        let same = MockReleaseClient::json(
            200,
            r#"{"tag_name": "v1.0.0", "name": "Caliber v1.0.0", "html_url": "https://evil.example/x"}"#,
        );
        let result = check_for_updates_with("1.0.0", &same).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::UpToDate);
        assert_eq!(result.release_name, None);
        assert_eq!(result.release_url, RELEASES_PAGE_URL);

        let older = MockReleaseClient::json(200, r#"{"tag_name": "v0.9.5"}"#);
        let result = check_for_updates_with("1.0.0", &older).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::Ahead);
        assert_eq!(result.latest_version, "0.9.5");
    }

    #[test]
    fn check_for_updates_maps_http_and_payload_errors_gracefully() {
        let not_found = MockReleaseClient::json(404, "{}");
        let err = check_for_updates_with("1.0.0", &not_found).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unavailable);
        assert!(err.message.contains("No published Caliber releases"));

        for status in [403, 429] {
            let limited = MockReleaseClient::json(status, "{}");
            let err = check_for_updates_with("1.0.0", &limited).unwrap_err();
            assert_eq!(err.code, ErrorCode::Unavailable);
            assert!(err.message.contains("rate limit"));
        }

        let server_err = MockReleaseClient::json(503, "{}");
        let err = check_for_updates_with("1.0.0", &server_err).unwrap_err();
        assert_eq!(err.code, ErrorCode::Unavailable);
        assert!(err.message.contains("HTTP 503"));

        let bad_json = MockReleaseClient::json(200, "{not-json");
        assert_eq!(
            check_for_updates_with("1.0.0", &bad_json).unwrap_err().code,
            ErrorCode::Unavailable
        );

        let draft = MockReleaseClient::json(200, r#"{"tag_name": "v1.2.0", "draft": true}"#);
        assert_eq!(
            check_for_updates_with("1.0.0", &draft).unwrap_err().code,
            ErrorCode::Unavailable
        );

        let pre =
            MockReleaseClient::json(200, r#"{"tag_name": "v1.2.0-rc.1", "prerelease": true}"#);
        assert_eq!(
            check_for_updates_with("1.0.0", &pre).unwrap_err().code,
            ErrorCode::Unavailable
        );

        let transport_err = MockReleaseClient::err(AppError::unavailable("offline"));
        assert_eq!(
            check_for_updates_with("1.0.0", &transport_err)
                .unwrap_err()
                .message,
            "offline"
        );
    }
}
