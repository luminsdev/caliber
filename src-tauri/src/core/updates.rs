use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::time::{Duration, Instant};

use base64::Engine;
use jiff::Timestamp;
use minisign_verify::{Error as MinisignError, PublicKey, Signature};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::core::atomic_io::{ensure_path_not_reparse, rename_with_retry};
use crate::core::error::{AppError, ErrorCode};
use crate::core::platform::updates::{
    DownloadTransportOutcome, HttpGetResponse, https_download_to_writer, https_get_json,
    https_get_text, launch_verified_nsis_installer, open_external_https_url,
};

pub const GITHUB_API_HOST: &str = "api.github.com";
pub const GITHUB_LATEST_RELEASE_PATH: &str = "/repos/luminsdev/caliber/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/luminsdev/caliber/releases";
const RELEASES_PAGE_PREFIX: &str = "https://github.com/luminsdev/caliber/releases/";
const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/luminsdev/caliber/releases/download/";
const MAX_RELEASE_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_RELEASE_URL_LEN: usize = 384;
pub const MAX_INSTALLER_DOWNLOAD_BYTES: u32 = 150 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: u32 = 8 * 1024;
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(100);
const PROGRESS_EMIT_BYTE_STEP: u32 = 256 * 1024;

/// Embedded Minisign public key used to verify Caliber NSIS installers signed by `release.yml`.
pub const UPDATER_PUBLIC_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDg4QjFFMzEwQkNDQzM5RDkKUldUWk9jeThFT094aUNUZGdPbGE2V3pGNy82WHpwZWI3bWhES09tbzUzdlJlNkZBNlZlMUZ1aTQK";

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
    pub installer_name: Option<String>,
    pub installer_size_bytes: Option<u32>,
    pub can_install_in_app: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateInstallStage {
    Downloading,
    Verifying,
    Installing,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum UpdateInstallOutcome {
    Launched,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub version: String,
    pub stage: UpdateInstallStage,
    pub downloaded_bytes: u32,
    pub total_bytes: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StagedUpdateOutcome {
    Verified {
        version: String,
        installer_name: String,
        installer_path: PathBuf,
    },
    Cancelled,
}

#[derive(Debug, Deserialize)]
struct GithubReleaseAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct GithubReleasePayload {
    tag_name: String,
    name: Option<String>,
    html_url: Option<String>,
    published_at: Option<String>,
    draft: Option<bool>,
    prerelease: Option<bool>,
    assets: Option<Vec<GithubReleaseAsset>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ResolvedReleaseAssets {
    installer_name: String,
    installer_url: String,
    installer_size_bytes: Option<u32>,
    signature_url: Option<String>,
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

fn expected_installer_filename(canonical_version: &str) -> String {
    format!("Caliber_{canonical_version}_x64-setup.exe")
}

fn expected_signature_filename(canonical_version: &str) -> String {
    format!("Caliber_{canonical_version}_x64-setup.exe.sig")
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

/// Validates that a release asset URL points strictly to Caliber's GitHub release downloads.
pub fn validate_release_asset_url(raw: &str) -> Result<String, AppError> {
    if raw.is_empty() || raw.len() > MAX_RELEASE_URL_LEN {
        return Err(AppError::unavailable("Invalid GitHub release asset URL."));
    }

    if !raw.starts_with(RELEASE_DOWNLOAD_PREFIX) {
        return Err(AppError::unavailable(
            "Release asset URL must point to Caliber GitHub Releases.",
        ));
    }

    if raw.contains("..")
        || !raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~:/".contains(&b))
    {
        return Err(AppError::unavailable(
            "Release asset URL contains disallowed characters.",
        ));
    }

    Ok(raw.to_string())
}

fn decode_public_key(encoded: &str) -> Result<PublicKey, AppError> {
    let trimmed = encoded.trim();
    if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed)
        && let Ok(decoded_text) = std::str::from_utf8(&decoded_bytes)
        && let Ok(key) = PublicKey::decode(decoded_text)
    {
        return Ok(key);
    }

    PublicKey::decode(trimmed)
        .or_else(|_| PublicKey::from_base64(trimmed))
        .map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Embedded Caliber update public key is invalid.",
            )
            .with_detail(err.to_string())
        })
}

fn decode_signature(raw: &str) -> Result<Signature, AppError> {
    let trimmed = raw.trim();
    if let Ok(decoded_bytes) = base64::engine::general_purpose::STANDARD.decode(trimmed)
        && let Ok(decoded_text) = std::str::from_utf8(&decoded_bytes)
        && let Ok(sig) = Signature::decode(decoded_text)
    {
        return Ok(sig);
    }

    Signature::decode(trimmed).map_err(|err| {
        AppError::unavailable("Update signature file is malformed or unreadable.")
            .with_detail(err.to_string())
    })
}

fn trusted_comment_field<'a>(trusted_comment: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}:");
    trusted_comment
        .split('\t')
        .find_map(|field| field.strip_prefix(&prefix))
}

fn verify_reader_signature_with<R: Read + Seek>(
    reader: &mut R,
    raw_signature: &str,
    encoded_public_key: &str,
    current_version: &SemVer,
    expected_version: &SemVer,
    expected_installer_name: &str,
) -> Result<(), AppError> {
    let public_key = decode_public_key(encoded_public_key)?;
    let signature = decode_signature(raw_signature)?;

    reader.seek(SeekFrom::Start(0)).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to rewind staged update installer for verification.",
        )
        .with_detail(err.to_string())
    })?;

    match public_key.verify_stream(&signature) {
        Ok(mut verifier) => {
            let mut buf = vec![0_u8; 64 * 1024];
            let mut total: u64 = 0;
            loop {
                let n = reader.read(&mut buf).map_err(|err| {
                    AppError::internal(
                        ErrorCode::Internal,
                        "Failed to read staged update installer for verification.",
                    )
                    .with_detail(err.to_string())
                })?;
                if n == 0 {
                    break;
                }
                total = total.saturating_add(u64::try_from(n).unwrap_or(u64::MAX));
                if total > u64::from(MAX_INSTALLER_DOWNLOAD_BYTES) {
                    return Err(AppError::unavailable(
                        "Downloaded installer exceeded the verification size limit.",
                    ));
                }
                verifier.update(&buf[..n]);
            }
            if total == 0 {
                return Err(AppError::unavailable(
                    "Downloaded installer is empty and was discarded.",
                ));
            }
            verifier.finalize().map_err(|err| {
                AppError::unavailable(
                    "Update signature verification failed. The downloaded installer was discarded.",
                )
                .with_detail(err.to_string())
            })?;
        }
        Err(MinisignError::UnsupportedLegacyMode) => {
            return Err(AppError::unavailable(
                "Legacy non-prehashed update signatures are not supported. Install manually from GitHub Releases.",
            ));
        }
        Err(err) => {
            return Err(AppError::unavailable(
                "Update signature verification failed. The downloaded installer was discarded.",
            )
            .with_detail(err.to_string()));
        }
    }

    // Only read `trusted_comment` AFTER cryptographic verification succeeds.
    let trusted_comment = signature.trusted_comment();
    let signed_version_raw = trusted_comment_field(trusted_comment, "version").ok_or_else(|| {
        AppError::unavailable(
            "Update signature is missing a signed version binding. Install manually from GitHub Releases.",
        )
    })?;
    let signed_version = SemVer::parse(signed_version_raw).ok_or_else(|| {
        AppError::unavailable("Update signature contains an invalid semantic version.")
            .with_detail(signed_version_raw.to_string())
    })?;

    if signed_version != *expected_version {
        return Err(AppError::unavailable(
            "Update signature version does not match the announced release. The download was discarded.",
        )
        .with_detail(format!(
            "signed={}, announced={}",
            signed_version.canonical(),
            expected_version.canonical()
        )));
    }
    if signed_version <= *current_version {
        return Err(AppError::unavailable(
            "Refusing to install an update that is not newer than the running Caliber version.",
        )
        .with_detail(format!(
            "signed={}, current={}",
            signed_version.canonical(),
            current_version.canonical()
        )));
    }

    let signed_file = trusted_comment_field(trusted_comment, "file").ok_or_else(|| {
        AppError::unavailable(
            "Update signature is missing a signed installer filename. Install manually from GitHub Releases.",
        )
    })?;
    if signed_file != expected_installer_name {
        return Err(AppError::unavailable(
            "Update signature filename does not match the expected Caliber installer. The download was discarded.",
        )
        .with_detail(format!(
            "signed_file={signed_file}, expected={expected_installer_name}"
        )));
    }

    Ok(())
}

pub(crate) trait ReleaseClient {
    fn fetch_latest_release(&self, user_agent: &str) -> Result<HttpGetResponse, AppError>;

    fn fetch_text(
        &self,
        url: &str,
        user_agent: &str,
        max_bytes: u32,
        cancel_flag: &AtomicBool,
    ) -> Result<Option<String>, AppError>;

    fn download_to_writer(
        &self,
        url: &str,
        user_agent: &str,
        max_bytes: u32,
        cancel_flag: &AtomicBool,
        writer: &mut dyn Write,
        on_progress: &mut dyn FnMut(u32, Option<u32>),
    ) -> Result<DownloadTransportOutcome, AppError>;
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

    fn fetch_text(
        &self,
        url: &str,
        user_agent: &str,
        max_bytes: u32,
        cancel_flag: &AtomicBool,
    ) -> Result<Option<String>, AppError> {
        https_get_text(url, user_agent, max_bytes, cancel_flag)
    }

    fn download_to_writer(
        &self,
        url: &str,
        user_agent: &str,
        max_bytes: u32,
        cancel_flag: &AtomicBool,
        writer: &mut dyn Write,
        on_progress: &mut dyn FnMut(u32, Option<u32>),
    ) -> Result<DownloadTransportOutcome, AppError> {
        let mut writer_ref = writer;
        https_download_to_writer(
            url,
            user_agent,
            max_bytes,
            cancel_flag,
            &mut writer_ref,
            on_progress,
        )
    }
}

struct ParsedLatestRelease {
    result: UpdateCheckResult,
    current_semver: SemVer,
    latest_semver: SemVer,
    assets: Option<ResolvedReleaseAssets>,
}

fn resolve_release_assets(
    canonical_latest: &str,
    assets: Option<&[GithubReleaseAsset]>,
) -> Option<ResolvedReleaseAssets> {
    let assets = assets?;
    let expected_installer = expected_installer_filename(canonical_latest);
    let expected_sig = expected_signature_filename(canonical_latest);

    let installer = assets
        .iter()
        .find(|asset| asset.name == expected_installer)?;
    let installer_url = validate_release_asset_url(&installer.browser_download_url).ok()?;
    let installer_size_bytes = match installer.size {
        Some(size) => {
            if size == 0 || size > u64::from(MAX_INSTALLER_DOWNLOAD_BYTES) {
                return None;
            }
            u32::try_from(size).ok()
        }
        None => None,
    };

    let signature_url = assets
        .iter()
        .find(|asset| asset.name == expected_sig)
        .and_then(|sig| {
            if let Some(size) = sig.size
                && (size == 0 || size > u64::from(MAX_SIGNATURE_BYTES))
            {
                return None;
            }
            validate_release_asset_url(&sig.browser_download_url).ok()
        });

    Some(ResolvedReleaseAssets {
        installer_name: expected_installer,
        installer_url,
        installer_size_bytes,
        signature_url,
    })
}

fn fetch_and_parse_latest_release(
    current_version: &str,
    client: &dyn ReleaseClient,
) -> Result<ParsedLatestRelease, AppError> {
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

    let canonical_latest = latest.canonical();
    let resolved_assets = resolve_release_assets(&canonical_latest, payload.assets.as_deref());
    let can_install_in_app = status == UpdateCheckStatus::UpdateAvailable
        && resolved_assets
            .as_ref()
            .is_some_and(|assets| assets.signature_url.is_some());

    let installer_name = resolved_assets
        .as_ref()
        .map(|assets| assets.installer_name.clone());
    let installer_size_bytes = resolved_assets
        .as_ref()
        .and_then(|assets| assets.installer_size_bytes);

    Ok(ParsedLatestRelease {
        result: UpdateCheckResult {
            status,
            current_version: current.canonical(),
            latest_version: canonical_latest,
            release_name,
            release_url,
            published_at,
            checked_at: Timestamp::now().to_string(),
            installer_name,
            installer_size_bytes,
            can_install_in_app,
        },
        current_semver: current,
        latest_semver: latest,
        assets: resolved_assets,
    })
}

pub(crate) fn check_for_updates_with(
    current_version: &str,
    client: &dyn ReleaseClient,
) -> Result<UpdateCheckResult, AppError> {
    Ok(fetch_and_parse_latest_release(current_version, client)?.result)
}

/// Checks GitHub Releases once on explicit user action. Never called automatically.
pub fn check_for_updates() -> Result<UpdateCheckResult, AppError> {
    check_for_updates_with(env!("CARGO_PKG_VERSION"), &WinHttpReleaseClient)
}

struct PartFileGuard {
    path: PathBuf,
    armed: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn prepare_update_cache_dir(cache_dir: &Path) -> Result<(), AppError> {
    if let Some(parent) = cache_dir.parent() {
        if fs::symlink_metadata(parent).is_ok() {
            ensure_path_not_reparse(parent, false, ErrorCode::Internal)?;
        } else {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::internal(
                    ErrorCode::Internal,
                    "Failed to create Caliber temporary update directory.",
                )
                .with_detail(err.to_string())
            })?;
            ensure_path_not_reparse(parent, false, ErrorCode::Internal)?;
        }
    }

    if fs::symlink_metadata(cache_dir).is_ok() {
        ensure_path_not_reparse(cache_dir, false, ErrorCode::Internal)?;
    } else {
        fs::create_dir_all(cache_dir).map_err(|err| {
            AppError::internal(
                ErrorCode::Internal,
                "Failed to create Caliber update staging directory.",
            )
            .with_detail(err.to_string())
        })?;
        ensure_path_not_reparse(cache_dir, false, ErrorCode::Internal)?;
    }

    Ok(())
}

fn open_exclusive_part_file(path: &Path) -> Result<File, AppError> {
    if fs::symlink_metadata(path).is_ok() {
        ensure_path_not_reparse(path, true, ErrorCode::Internal)?;
        let _ = fs::remove_file(path);
    }

    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Exclusive lock while downloading and verifying to prevent concurrent tampering.
        opts.share_mode(0);
    }

    opts.open(path).map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to create temporary update file.",
        )
        .with_detail(err.to_string())
    })
}

pub fn default_update_cache_dir() -> PathBuf {
    std::env::temp_dir().join("Caliber").join("updates")
}

/// Removes leftover staged `.exe` and `.part` files inside a dedicated update cache directory.
pub(crate) fn cleanup_update_cache_in(cache_dir: &Path) {
    if !cache_dir.exists() {
        return;
    }
    if let Some(parent) = cache_dir.parent()
        && ensure_path_not_reparse(parent, false, ErrorCode::Internal).is_err()
    {
        return;
    }
    if ensure_path_not_reparse(cache_dir, false, ErrorCode::Internal).is_err() {
        return;
    }

    let Ok(entries) = fs::read_dir(cache_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file()
            || ensure_path_not_reparse(&path, true, ErrorCode::Internal).is_err()
        {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.ends_with(".exe") || name.ends_with(".part") {
            let _ = fs::remove_file(&path);
        }
    }
}

/// Best-effort startup cleanup for previously staged update installers in `%TEMP%\Caliber\updates\`.
pub fn cleanup_stale_update_cache() {
    cleanup_update_cache_in(&default_update_cache_dir());
}

#[allow(
    clippy::too_many_arguments,
    reason = "Pure test-injectable staging entry point separates network, key, paths, and cancellation"
)]
pub(crate) fn stage_verified_update_with<F>(
    current_version: &str,
    expected_version: Option<&str>,
    encoded_public_key: &str,
    cache_dir: &Path,
    client: &dyn ReleaseClient,
    cancel_flag: &AtomicBool,
    mut on_progress: F,
) -> Result<StagedUpdateOutcome, AppError>
where
    F: FnMut(UpdateProgress),
{
    if cancel_flag.load(AtomicOrdering::Acquire) {
        return Ok(StagedUpdateOutcome::Cancelled);
    }

    let parsed = fetch_and_parse_latest_release(current_version, client)?;
    let latest_version = parsed.result.latest_version.clone();

    if parsed.result.status != UpdateCheckStatus::UpdateAvailable {
        return Err(AppError::user(
            ErrorCode::InvalidInput,
            "Caliber is already up to date.",
        ));
    }

    if let Some(expected_raw) = expected_version {
        let expected_semver = SemVer::parse(expected_raw).ok_or_else(|| {
            AppError::user(
                ErrorCode::InvalidInput,
                "Requested update version is not valid SemVer.",
            )
        })?;
        if expected_semver != parsed.latest_semver {
            return Err(AppError::unavailable(
                "A newer Caliber release was published since your last check. Click Check for Updates to refresh.",
            )
            .with_detail(format!(
                "expected={}, latest={}",
                expected_semver.canonical(),
                latest_version
            )));
        }
    }

    let assets = parsed.assets.ok_or_else(|| {
        AppError::unavailable(
            "This release does not publish a compatible Windows x64 installer. Open the GitHub Releases page instead.",
        )
    })?;
    let signature_url = assets.signature_url.ok_or_else(|| {
        AppError::unavailable(
            "This release does not include a cryptographic signature (.sig). Install manually from GitHub Releases.",
        )
    })?;

    if cancel_flag.load(AtomicOrdering::Acquire) {
        on_progress(UpdateProgress {
            version: latest_version,
            stage: UpdateInstallStage::Cancelled,
            downloaded_bytes: 0,
            total_bytes: assets.installer_size_bytes,
        });
        return Ok(StagedUpdateOutcome::Cancelled);
    }

    let user_agent = format!("Caliber/{current_version}");
    let Some(signature_text) = client.fetch_text(
        &signature_url,
        &user_agent,
        MAX_SIGNATURE_BYTES,
        cancel_flag,
    )?
    else {
        on_progress(UpdateProgress {
            version: latest_version,
            stage: UpdateInstallStage::Cancelled,
            downloaded_bytes: 0,
            total_bytes: assets.installer_size_bytes,
        });
        return Ok(StagedUpdateOutcome::Cancelled);
    };

    // Fail fast on malformed signatures before downloading the full installer.
    let _ = decode_public_key(encoded_public_key)?;
    let _ = decode_signature(&signature_text)?;

    prepare_update_cache_dir(cache_dir)?;

    let part_path = cache_dir.join(format!(
        "{}.{}.part",
        assets.installer_name,
        std::process::id()
    ));
    let final_path = cache_dir.join(&assets.installer_name);
    let mut part_guard = PartFileGuard::new(part_path.clone());
    let mut part_file = open_exclusive_part_file(&part_path)?;

    let mut last_emit_at: Option<Instant> = None;
    let mut last_emit_bytes: u32 = 0;
    let announced_total = assets.installer_size_bytes;

    let download_outcome = {
        let version_for_cb = latest_version.clone();
        let mut emit = |downloaded: u32, transport_total: Option<u32>| {
            let total = transport_total.or(announced_total);
            let now = Instant::now();
            let is_first = last_emit_at.is_none();
            let is_complete = total.is_some_and(|t| downloaded >= t);
            let enough_time =
                last_emit_at.is_some_and(|t| now.duration_since(t) >= PROGRESS_EMIT_INTERVAL);
            let enough_bytes =
                downloaded.saturating_sub(last_emit_bytes) >= PROGRESS_EMIT_BYTE_STEP;
            if is_first || is_complete || enough_time || enough_bytes {
                last_emit_at = Some(now);
                last_emit_bytes = downloaded;
                on_progress(UpdateProgress {
                    version: version_for_cb.clone(),
                    stage: UpdateInstallStage::Downloading,
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                });
            }
        };

        client.download_to_writer(
            &assets.installer_url,
            &user_agent,
            MAX_INSTALLER_DOWNLOAD_BYTES,
            cancel_flag,
            &mut part_file,
            &mut emit,
        )?
    };

    let bytes_written = match download_outcome {
        DownloadTransportOutcome::Cancelled => {
            drop(part_file);
            drop(part_guard);
            on_progress(UpdateProgress {
                version: latest_version,
                stage: UpdateInstallStage::Cancelled,
                downloaded_bytes: last_emit_bytes,
                total_bytes: announced_total,
            });
            return Ok(StagedUpdateOutcome::Cancelled);
        }
        DownloadTransportOutcome::Completed { bytes_written } => bytes_written,
    };

    part_file.flush().map_err(|err| {
        AppError::internal(
            ErrorCode::Internal,
            "Failed to flush downloaded update installer.",
        )
        .with_detail(err.to_string())
    })?;

    if cancel_flag.load(AtomicOrdering::Acquire) {
        drop(part_file);
        drop(part_guard);
        on_progress(UpdateProgress {
            version: latest_version,
            stage: UpdateInstallStage::Cancelled,
            downloaded_bytes: bytes_written,
            total_bytes: Some(bytes_written),
        });
        return Ok(StagedUpdateOutcome::Cancelled);
    }

    on_progress(UpdateProgress {
        version: latest_version.clone(),
        stage: UpdateInstallStage::Verifying,
        downloaded_bytes: bytes_written,
        total_bytes: Some(bytes_written),
    });

    verify_reader_signature_with(
        &mut part_file,
        &signature_text,
        encoded_public_key,
        &parsed.current_semver,
        &parsed.latest_semver,
        &assets.installer_name,
    )?;

    if cancel_flag.load(AtomicOrdering::Acquire) {
        drop(part_file);
        drop(part_guard);
        on_progress(UpdateProgress {
            version: latest_version,
            stage: UpdateInstallStage::Cancelled,
            downloaded_bytes: bytes_written,
            total_bytes: Some(bytes_written),
        });
        return Ok(StagedUpdateOutcome::Cancelled);
    }

    drop(part_file);

    if fs::symlink_metadata(&final_path).is_ok() {
        ensure_path_not_reparse(&final_path, true, ErrorCode::Internal)?;
        let _ = fs::remove_file(&final_path);
    }
    rename_with_retry(&part_path, &final_path, ErrorCode::Internal)?;
    part_guard.disarm();

    on_progress(UpdateProgress {
        version: latest_version.clone(),
        stage: UpdateInstallStage::Installing,
        downloaded_bytes: bytes_written,
        total_bytes: Some(bytes_written),
    });

    Ok(StagedUpdateOutcome::Verified {
        version: latest_version,
        installer_name: assets.installer_name,
        installer_path: final_path,
    })
}

/// Downloads and cryptographically verifies the latest Caliber installer into `%TEMP%\Caliber\updates\`.
pub fn stage_verified_update<F>(
    expected_version: Option<&str>,
    cancel_flag: &AtomicBool,
    on_progress: F,
) -> Result<StagedUpdateOutcome, AppError>
where
    F: FnMut(UpdateProgress),
{
    stage_verified_update_with(
        env!("CARGO_PKG_VERSION"),
        expected_version,
        UPDATER_PUBLIC_KEY,
        &default_update_cache_dir(),
        &WinHttpReleaseClient,
        cancel_flag,
        on_progress,
    )
}

/// Launches a previously verified NSIS installer in passive update+relaunch mode (`/P /UPDATE /R`).
pub fn launch_staged_installer(installer_path: &Path) -> Result<(), AppError> {
    ensure_path_not_reparse(installer_path, true, ErrorCode::Internal)?;
    launch_verified_nsis_installer(installer_path)
}

/// Launches a previously verified NSIS installer unless cancellation was requested before launch.
///
/// Returns `Ok(true)` if the installer was launched, or `Ok(false)` after removing the staged
/// installer file if `cancel_flag` was set before launch.
pub fn launch_staged_installer_if_not_cancelled(
    installer_path: &Path,
    cancel_flag: &AtomicBool,
) -> Result<bool, AppError> {
    if cancel_flag.load(AtomicOrdering::Acquire) {
        let _ = fs::remove_file(installer_path);
        return Ok(false);
    }
    launch_staged_installer(installer_path)?;
    Ok(true)
}

/// Opens either a validated release URL or the canonical Caliber Releases page.
pub fn open_release_page(url: Option<&str>) -> Result<(), AppError> {
    let target = validate_release_url(url.unwrap_or(RELEASES_PAGE_URL))?;
    open_external_https_url(&target)
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use tempfile::TempDir;

    use super::*;

    const TEST_PUB_KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEJBQTNBRDQ1REQ5NEYyMUMKUldRYzhwVGRSYTJqdXMvZU5FNDVVZmpKVldvVjNGb1Urd1BpRDBLTVNDelFneVZFZEZFTHM1SlEK";
    const TEST_INSTALLER_BYTES: &[u8] = b"caliber-test-installer-payload";
    const TEST_SIG_1_2_0: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVRYzhwVGRSYTJqdXI1b1lOcVd1bWllb0dIMFJxQXd0dW4wOWZLWWpCckIvQ2hkYW54REJqaFQ4VzYwcEhvYjJZNWkzYXRwcUhaRlYveWNnNE43bElxT3cxZzZPbEErdlF3PQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NzAyNDQzCWZpbGU6Q2FsaWJlcl8xLjIuMF94NjQtc2V0dXAuZXhlCXZlcnNpb246MS4yLjAKaTdrN1laOEIzbDliRXNqWE11SFFpa3VVUUc5L2NjZlU1RmVKRmFhK1B1U01MeEx0T2VGN3RJK3pzMWZRT001SjBXVmxzdzRURUwxMUNkT213RGZVRFE9PQo=";

    const TEST_PUB_KEY_NO_VER: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEQ1MDRCM0ExMUUwRDY5RTUKUldUbGFRMGVvYk1FMVg1a1d1VlE5Z1Q5dWdpRlIxNFBCSHJudE91aWFJazNsMXNoOWU2NGJ6cm8K";
    const TEST_SIG_NO_VER: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVUbGFRMGVvYk1FMVlrK0ZiN1lKVFpTQ0MzVGdjTDM1anh5aGp1QS8wU3laRVg3c2VxeWEySUtNZzhhdXVmRXdYV2tRTnpnNXFNT3duR0lLNDR1Uk5oUHF1aWZrOXNUK1FJPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NzAyNDU4CWZpbGU6Q2FsaWJlcl8xLjIuMF94NjQtc2V0dXAuZXhlCk8zUCt5U016d2hLbHpYVFBGUEo3Z2pKanNQRWE4UTRBbmxSbW9ZdFFRWkl2Lyszd2dWQ1Fta0tFSkNFajlHK2xmTE0xOU9WRTc4eVUyNUh6V1B5VEJRPT0K";

    struct MockReleaseClient {
        release_result: Result<HttpGetResponse, AppError>,
        sig_result: Result<Option<String>, AppError>,
        installer_bytes: Vec<u8>,
        cancel_during_download: bool,
    }

    impl MockReleaseClient {
        fn json(status_code: u16, body: &str) -> Self {
            Self {
                release_result: Ok(HttpGetResponse {
                    status_code,
                    body: body.as_bytes().to_vec(),
                }),
                sig_result: Ok(Some(TEST_SIG_1_2_0.to_string())),
                installer_bytes: TEST_INSTALLER_BYTES.to_vec(),
                cancel_during_download: false,
            }
        }

        fn err(err: AppError) -> Self {
            Self {
                release_result: Err(err),
                sig_result: Ok(None),
                installer_bytes: Vec::new(),
                cancel_during_download: false,
            }
        }
    }

    impl ReleaseClient for MockReleaseClient {
        fn fetch_latest_release(&self, _user_agent: &str) -> Result<HttpGetResponse, AppError> {
            self.release_result.clone()
        }

        fn fetch_text(
            &self,
            _url: &str,
            _user_agent: &str,
            _max_bytes: u32,
            cancel_flag: &AtomicBool,
        ) -> Result<Option<String>, AppError> {
            if cancel_flag.load(AtomicOrdering::Acquire) {
                return Ok(None);
            }
            self.sig_result.clone()
        }

        fn download_to_writer(
            &self,
            _url: &str,
            _user_agent: &str,
            _max_bytes: u32,
            cancel_flag: &AtomicBool,
            writer: &mut dyn Write,
            on_progress: &mut dyn FnMut(u32, Option<u32>),
        ) -> Result<DownloadTransportOutcome, AppError> {
            let total = u32::try_from(self.installer_bytes.len()).unwrap_or(0);
            on_progress(0, Some(total));
            if self.cancel_during_download || cancel_flag.load(AtomicOrdering::Acquire) {
                let half = self.installer_bytes.len() / 2;
                let _ = writer.write_all(&self.installer_bytes[..half]);
                on_progress(u32::try_from(half).unwrap_or(0), Some(total));
                return Ok(DownloadTransportOutcome::Cancelled);
            }
            writer.write_all(&self.installer_bytes).unwrap();
            on_progress(total, Some(total));
            Ok(DownloadTransportOutcome::Completed {
                bytes_written: total,
            })
        }
    }

    fn release_json_with_assets(version: &str, include_sig: bool) -> String {
        let installer_name = format!("Caliber_{version}_x64-setup.exe");
        let sig_entry = if include_sig {
            format!(
                r#",{{
                  "name": "{installer_name}.sig",
                  "browser_download_url": "https://github.com/luminsdev/caliber/releases/download/v{version}/{installer_name}.sig",
                  "size": 360
                }}"#
            )
        } else {
            String::new()
        };
        format!(
            r#"{{
              "tag_name": "v{version}",
              "name": "Verified Updates",
              "html_url": "https://github.com/luminsdev/caliber/releases/tag/v{version}",
              "published_at": "2026-12-20T08:00:00Z",
              "draft": false,
              "prerelease": false,
              "assets": [
                {{
                  "name": "{installer_name}",
                  "browser_download_url": "https://github.com/luminsdev/caliber/releases/download/v{version}/{installer_name}",
                  "size": {}
                }}{sig_entry}
              ]
            }}"#,
            TEST_INSTALLER_BYTES.len()
        )
    }

    #[test]
    fn embedded_updater_public_key_decodes_cleanly() {
        assert!(decode_public_key(UPDATER_PUBLIC_KEY).is_ok());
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
    fn check_for_updates_detects_signed_assets_and_graceful_unsigned_fallback() {
        let signed = MockReleaseClient::json(200, &release_json_with_assets("1.2.0", true));
        let result = check_for_updates_with("1.1.1", &signed).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::UpdateAvailable);
        assert_eq!(
            result.installer_name.as_deref(),
            Some("Caliber_1.2.0_x64-setup.exe")
        );
        assert_eq!(
            result.installer_size_bytes,
            Some(u32::try_from(TEST_INSTALLER_BYTES.len()).unwrap())
        );
        assert!(result.can_install_in_app);

        let unsigned_release =
            MockReleaseClient::json(200, &release_json_with_assets("1.2.0", false));
        let result = check_for_updates_with("1.1.1", &unsigned_release).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::UpdateAvailable);
        assert!(!result.can_install_in_app);

        let same = MockReleaseClient::json(
            200,
            r#"{"tag_name": "v1.1.1", "name": "Caliber v1.1.1", "html_url": "https://evil.example/x"}"#,
        );
        let result = check_for_updates_with("1.1.1", &same).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::UpToDate);
        assert_eq!(result.release_name, None);
        assert_eq!(result.release_url, RELEASES_PAGE_URL);
        assert!(!result.can_install_in_app);

        let older = MockReleaseClient::json(200, r#"{"tag_name": "v0.9.5"}"#);
        let result = check_for_updates_with("1.1.1", &older).unwrap();
        assert_eq!(result.status, UpdateCheckStatus::Ahead);
        assert!(!result.can_install_in_app);
    }

    #[test]
    fn verify_signature_accepts_valid_signed_installer_and_rejects_tampering_or_downgrades() {
        let current = SemVer::parse("1.1.1").unwrap();
        let target = SemVer::parse("1.2.0").unwrap();
        let mut cursor = Cursor::new(TEST_INSTALLER_BYTES.to_vec());

        verify_reader_signature_with(
            &mut cursor,
            TEST_SIG_1_2_0,
            TEST_PUB_KEY,
            &current,
            &target,
            "Caliber_1.2.0_x64-setup.exe",
        )
        .unwrap();

        // Tampered payload bytes must fail
        let mut tampered = Cursor::new(b"caliber-tampered-payload".to_vec());
        assert!(
            verify_reader_signature_with(
                &mut tampered,
                TEST_SIG_1_2_0,
                TEST_PUB_KEY,
                &current,
                &target,
                "Caliber_1.2.0_x64-setup.exe",
            )
            .is_err()
        );

        // Wrong public key must fail
        assert!(
            verify_reader_signature_with(
                &mut cursor,
                TEST_SIG_1_2_0,
                UPDATER_PUBLIC_KEY,
                &current,
                &target,
                "Caliber_1.2.0_x64-setup.exe",
            )
            .is_err()
        );

        // Announced version mismatch must fail
        let wrong_announced = SemVer::parse("1.3.0").unwrap();
        assert!(
            verify_reader_signature_with(
                &mut cursor,
                TEST_SIG_1_2_0,
                TEST_PUB_KEY,
                &current,
                &wrong_announced,
                "Caliber_1.2.0_x64-setup.exe",
            )
            .is_err()
        );

        // Downgrade / same-version must fail
        let same_current = SemVer::parse("1.2.0").unwrap();
        assert!(
            verify_reader_signature_with(
                &mut cursor,
                TEST_SIG_1_2_0,
                TEST_PUB_KEY,
                &same_current,
                &target,
                "Caliber_1.2.0_x64-setup.exe",
            )
            .is_err()
        );

        // Filename mismatch must fail
        assert!(
            verify_reader_signature_with(
                &mut cursor,
                TEST_SIG_1_2_0,
                TEST_PUB_KEY,
                &current,
                &target,
                "Caliber_1.2.0_evil.exe",
            )
            .is_err()
        );

        // Signature lacking `version:` in trusted comment must fail
        let err = verify_reader_signature_with(
            &mut cursor,
            TEST_SIG_NO_VER,
            TEST_PUB_KEY_NO_VER,
            &current,
            &target,
            "Caliber_1.2.0_x64-setup.exe",
        )
        .unwrap_err();
        assert!(err.message.contains("missing a signed version"));
    }

    #[test]
    fn stage_verified_update_succeeds_cleans_up_on_failure_and_cancellation() {
        let temp = TempDir::new().unwrap();
        let cache_dir = temp.path().join("updates");
        let cancel = AtomicBool::new(false);

        // 1. Happy path: stages verified file and emits Downloading -> Verifying -> Installing
        let client = MockReleaseClient::json(200, &release_json_with_assets("1.2.0", true));
        let mut stages = Vec::new();
        let outcome = stage_verified_update_with(
            "1.1.1",
            Some("1.2.0"),
            TEST_PUB_KEY,
            &cache_dir,
            &client,
            &cancel,
            |progress| stages.push(progress.stage),
        )
        .unwrap();

        assert!(matches!(outcome, StagedUpdateOutcome::Verified { .. }));
        if let StagedUpdateOutcome::Verified {
            version,
            installer_name,
            installer_path,
        } = outcome
        {
            assert_eq!(version, "1.2.0");
            assert_eq!(installer_name, "Caliber_1.2.0_x64-setup.exe");
            assert_eq!(fs::read(&installer_path).unwrap(), TEST_INSTALLER_BYTES);
        }
        assert!(stages.contains(&UpdateInstallStage::Downloading));
        assert!(stages.contains(&UpdateInstallStage::Verifying));
        assert_eq!(stages.last(), Some(&UpdateInstallStage::Installing));

        // 2. Startup cleanup removes staged installer and leftover .part files
        let leftover_part = cache_dir.join("stale.part");
        fs::write(&leftover_part, b"partial").unwrap();
        cleanup_update_cache_in(&cache_dir);
        assert!(fs::read_dir(&cache_dir).unwrap().next().is_none());

        // 3. Cancellation removes partial file and returns Cancelled
        let mut cancelling_client =
            MockReleaseClient::json(200, &release_json_with_assets("1.2.0", true));
        cancelling_client.cancel_during_download = true;
        let outcome = stage_verified_update_with(
            "1.1.1",
            Some("1.2.0"),
            TEST_PUB_KEY,
            &cache_dir,
            &cancelling_client,
            &cancel,
            |_| {},
        )
        .unwrap();
        assert_eq!(outcome, StagedUpdateOutcome::Cancelled);
        assert!(fs::read_dir(&cache_dir).unwrap().next().is_none());

        // 4. Tampered bytes fail verification and leave zero files behind
        let mut tampered_client =
            MockReleaseClient::json(200, &release_json_with_assets("1.2.0", true));
        tampered_client.installer_bytes = b"corrupted-binary".to_vec();
        let err = stage_verified_update_with(
            "1.1.1",
            Some("1.2.0"),
            TEST_PUB_KEY,
            &cache_dir,
            &tampered_client,
            &cancel,
            |_| {},
        )
        .unwrap_err();
        assert!(err.message.contains("verification failed"));
        assert!(fs::read_dir(&cache_dir).unwrap().next().is_none());

        // 5. Cancellation raised during Verifying stops before renaming or emitting Installing
        let cancel_during_verify = AtomicBool::new(false);
        let mut verify_cancel_stages = Vec::new();
        let outcome = stage_verified_update_with(
            "1.1.1",
            Some("1.2.0"),
            TEST_PUB_KEY,
            &cache_dir,
            &client,
            &cancel_during_verify,
            |progress| {
                verify_cancel_stages.push(progress.stage);
                if progress.stage == UpdateInstallStage::Verifying {
                    cancel_during_verify.store(true, AtomicOrdering::Release);
                }
            },
        )
        .unwrap();
        assert_eq!(outcome, StagedUpdateOutcome::Cancelled);
        assert!(verify_cancel_stages.contains(&UpdateInstallStage::Verifying));
        assert!(!verify_cancel_stages.contains(&UpdateInstallStage::Installing));
        assert_eq!(
            verify_cancel_stages.last(),
            Some(&UpdateInstallStage::Cancelled)
        );
        assert!(
            fs::read_dir(&cache_dir).unwrap().next().is_none(),
            "post-verification cancel must leave no .part or final installer behind"
        );
    }

    #[test]
    fn launch_staged_installer_if_not_cancelled_removes_file_without_launching_when_cancelled() {
        let temp = TempDir::new().unwrap();
        let staged = temp.path().join("Caliber_1.2.0_x64-setup.exe");
        fs::write(&staged, TEST_INSTALLER_BYTES).unwrap();

        let cancel = AtomicBool::new(true);
        let launched = launch_staged_installer_if_not_cancelled(&staged, &cancel).unwrap();
        assert!(!launched);
        assert!(
            !staged.exists(),
            "cancelled pre-launch check must clean up staged installer"
        );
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
