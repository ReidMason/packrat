//! HTTP client for the Packrat Axum API (`/api/*`).
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use reqwest::{RequestBuilder, StatusCode};
use serde::de::IgnoredAny;
use serde::{Deserialize, Serialize};

use crate::photo::Photo;

fn with_bearer(req: RequestBuilder, token: Option<&str>) -> RequestBuilder {
    if let Some(t) = token.map(str::trim).filter(|s| !s.is_empty()) {
        req.header(AUTHORIZATION, format!("Bearer {t}"))
    } else {
        req
    }
}

/// Sends as the signed-in person, and ends their session in the app if the server rejects it.
async fn send_as(
    req: RequestBuilder,
    token: Option<&str>,
) -> Result<reqwest::Response, reqwest::Error> {
    let resp = with_bearer(req, token).send().await?;
    if let (StatusCode::UNAUTHORIZED, Some(token)) = (resp.status(), token) {
        crate::session::reject(token);
    }
    Ok(resp)
}

#[derive(Debug, Clone, Deserialize)]
pub struct SuccessBody<T> {
    pub data: T,
}

#[derive(Debug, Clone, Deserialize)]
struct ErrorEnvelope {
    message: String,
}

#[derive(Debug, Clone, Deserialize)]
struct ErrorBody {
    error: ErrorEnvelope,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct HealthDto {
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReadyDto {
    pub status: String,
    pub database: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct TagDto {
    pub id: i64,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct AssetDto {
    pub id: i64,
    pub tenant_id: i64,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub is_container: bool,
    #[serde(default)]
    pub has_photo: bool,
    pub created: String,
    pub deleted: Option<String>,
    #[serde(default)]
    pub tags: Vec<TagDto>,
}

/// What an assistant may do with an access token.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenAccess {
    View,
    #[default]
    ViewAndEdit,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AccessTokenDto {
    pub id: i64,
    pub name: String,
    pub access: TokenAccess,
    pub created: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CreatedAccessTokenDto {
    pub id: i64,
    pub name: String,
    pub secret: String,
}

#[derive(Serialize)]
struct CreateAccessTokenRequest {
    name: String,
    access: TokenAccess,
}

/// How far the suggested details of a draft have got.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DraftState {
    Waiting,
    Processing,
    Ready,
    Failed,
}

impl DraftState {
    /// Suggested details may still arrive.
    pub fn is_unfinished(self) -> bool {
        matches!(self, Self::Waiting | Self::Processing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelProblem {
    Unreachable,
    Refused,
}

/// A draft in the inbox, without its photo.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DraftDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    pub state: DraftState,
    /// Suggesting details failed, but the server will try again by itself.
    #[serde(default)]
    pub retrying: bool,
    /// Why the model can't be used at the moment, which keeps every draft waiting.
    #[serde(default)]
    pub model_problem: Option<ModelProblem>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub location_id: Option<i64>,
    #[serde(default)]
    pub is_container: bool,
    /// The fields a person chose, including any they left empty on purpose.
    #[serde(default)]
    pub edited_fields: Vec<String>,
    /// Goes up with every change to the details above.
    pub revision: i64,
}

/// A photo of several things, until drafts replace it. It is never [`DraftState::Ready`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GroupPhotoDto {
    pub id: i64,
    pub tenant_id: i64,
    pub added_by: String,
    pub created: String,
    pub state: DraftState,
    /// Splitting it failed, but the server will try again by itself.
    #[serde(default)]
    pub retrying: bool,
    #[serde(default)]
    pub model_problem: Option<ModelProblem>,
}

/// Where a draft would go if approved now.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum DraftLocationDto {
    Chosen { id: i64, name: String },
    Suggested(LocationSuggestionDto),
    Unavailable,
    None,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LocatedDraftDto {
    pub draft_id: i64,
    #[serde(flatten)]
    pub location: DraftLocationDto,
}

/// Changes to a draft. `None` leaves a field alone; a blank or `null` one is cleared on purpose.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DraftChanges {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location_id: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_container: Option<bool>,
}

/// Why a request about a draft failed.
#[derive(Debug, Clone, PartialEq)]
pub enum DraftError {
    /// Someone approved or discarded it.
    AlreadyHandled(String),
    Other(String),
}

impl DraftError {
    fn other(error: impl std::fmt::Display) -> Self {
        Self::Other(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct UserDto {
    pub id: i64,
    pub email: String,
    pub created: String,
    pub updated: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct TenantDto {
    pub id: i64,
    pub name: String,
    pub created: String,
    pub updated: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LoginDto {
    pub user_id: i64,
    pub token: String,
}

#[derive(Debug, Serialize)]
pub struct CreateAssetRequest {
    pub name: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<i64>,
    pub is_container: bool,
    /// Names of existing or new tags.
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeaturesDto {
    pub suggest_details: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestDetailsRequest {
    pub name: String,
    pub description: String,
}

/// `None` and empty fields have nothing suggested for them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct SuggestedDetailsDto {
    pub name: Option<String>,
    pub description: Option<String>,
    pub tags: Vec<String>,
    pub is_container: Option<bool>,
}

/// What a model would change about an asset. Its tags are all missing from the asset.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct AssetImprovementsDto {
    pub description: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReviewedTagDto {
    pub name: String,
    /// The workspace does not have this tag yet.
    pub is_new: bool,
}

/// Tags suggested for an existing asset, all missing from it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TagReviewDto {
    pub id: i64,
    pub asset: AssetDto,
    pub tags: Vec<ReviewedTagDto>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct TagReviewsDto {
    /// Assets the model still has to look at, including those being retried.
    pub waiting: usize,
    pub retrying: usize,
    pub failed: usize,
    #[serde(default)]
    pub model_problem: Option<ModelProblem>,
    pub ready: Vec<TagReviewDto>,
}

/// `None` fields are left unchanged. A blank description clears it. `add_tags` keeps the tags the
/// asset has.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct UpdateAssetRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Option<i64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_container: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub add_tags: Vec<String>,
    pub expected: ExpectedAsset,
}

/// Values an asset must still have for an update to be saved. `None` fields are not checked.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ExpectedAsset {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<Option<i64>>,
}

/// What is known so far about an asset that needs a location.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SuggestLocationsRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<i64>,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
}

impl SuggestLocationsRequest {
    pub fn is_blank(&self) -> bool {
        self.name.is_empty() && self.description.is_empty() && self.tags.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LocationSuggestionDto {
    pub id: i64,
    pub name: String,
    pub reasons: Vec<String>,
}

fn tenant_assets_base(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/assets", http_base(base))
}

fn tenant_drafts_url(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/drafts", http_base(base))
}

fn draft_url(base: &str, tenant_id: i64, id: i64) -> String {
    format!("{}/{id}", tenant_drafts_url(base, tenant_id))
}

fn tenant_group_photos_url(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/group-photos", http_base(base))
}

pub fn group_photo_url(base: &str, tenant_id: i64, id: i64) -> String {
    format!("{}/{id}/photo", tenant_group_photos_url(base, tenant_id))
}

pub fn asset_photo_url(base: &str, tenant_id: i64, id: i64) -> String {
    format!("{}/{id}/photo", tenant_assets_base(base, tenant_id))
}

pub fn draft_photo_url(base: &str, tenant_id: i64, id: i64) -> String {
    format!("{}/photo", draft_url(base, tenant_id, id))
}

fn tag_reviews_url(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/tag-reviews", http_base(base))
}

fn tenant_tags_search_url(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/tags/search", http_base(base))
}

fn tenant_tags_url(base: &str, tenant_id: i64) -> String {
    format!("{}/api/tenants/{tenant_id}/tags", http_base(base))
}

fn asset_tags_url(base: &str, tenant_id: i64, asset_id: i64) -> String {
    format!("{}/{}/tags", tenant_assets_base(base, tenant_id), asset_id)
}

fn normalize_base(base: &str) -> String {
    base.trim().trim_end_matches('/').to_string()
}

#[cfg(target_arch = "wasm32")]
fn wasm_default_http_base() -> String {
    let Some(win) = web_sys::window() else {
        return "http://127.0.0.1:3000".to_string();
    };
    let Ok(origin) = win.location().origin() else {
        return "http://127.0.0.1:3000".to_string();
    };
    let origin = origin.trim_end_matches('/').to_string();
    if origin.is_empty() {
        return "http://127.0.0.1:3000".to_string();
    }
    let host_lc = win
        .location()
        .hostname()
        .ok()
        .unwrap_or_default()
        .to_lowercase();
    let port = win.location().port().unwrap_or_default();
    let local = host_lc == "localhost"
        || host_lc == "127.0.0.1"
        || host_lc == "[::1]"
        || host_lc.ends_with(".localhost");
    if local && !port.is_empty() && port != "3000" {
        return "http://127.0.0.1:3000".to_string();
    }
    origin
}

fn http_base(configured: &str) -> String {
    let b = normalize_base(configured);
    if !b.is_empty() {
        return b;
    }
    #[cfg(target_arch = "wasm32")]
    {
        wasm_default_http_base()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        "http://127.0.0.1:3000".to_string()
    }
}

async fn map_api_error(resp: reqwest::Response) -> String {
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if let Ok(body) = serde_json::from_str::<ErrorBody>(&text) {
        return format!("{status}: {}", body.error.message);
    }
    if text.is_empty() {
        status.to_string()
    } else {
        format!("{status}: {text}")
    }
}

pub async fn fetch_health(base: &str) -> Result<HealthDto, String> {
    let url = format!("{}/api/health", http_base(base));
    let resp = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<HealthDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn fetch_ready(base: &str) -> Result<ReadyDto, String> {
    let url = format!("{}/api/ready", http_base(base));
    let resp = reqwest::Client::new()
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<ReadyDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Liveness and readiness in one round-trip pair (for the dashboard).
pub async fn fetch_api_status(base: &str) -> (Result<HealthDto, String>, Result<ReadyDto, String>) {
    let h = fetch_health(base).await;
    let r = fetch_ready(base).await;
    (h, r)
}

pub async fn list_assets(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Vec<AssetDto>, String> {
    let url = tenant_assets_base(base, tenant_id);
    let resp = send_as(reqwest::Client::new().get(&url), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<Vec<AssetDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn get_asset(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<AssetDto, String> {
    let url = format!("{}/{}", tenant_assets_base(base, tenant_id), id);
    let resp = send_as(reqwest::Client::new().get(&url), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<AssetDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn create_asset(
    base: &str,
    tenant_id: i64,
    body: &CreateAssetRequest,
    token: Option<&str>,
) -> Result<AssetDto, String> {
    let url = tenant_assets_base(base, tenant_id);
    let resp = send_as(reqwest::Client::new().post(&url).json(body), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<AssetDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

pub async fn update_asset(
    base: &str,
    tenant_id: i64,
    id: i64,
    body: &UpdateAssetRequest,
    token: Option<&str>,
) -> Result<(), String> {
    let url = format!("{}/{}", tenant_assets_base(base, tenant_id), id);
    let resp = send_as(reqwest::Client::new().patch(&url).json(body), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    Ok(())
}

/// Adds a photo to an asset, or replaces the one it has.
pub async fn set_asset_photo(
    base: &str,
    tenant_id: i64,
    id: i64,
    photo: Photo,
    token: Option<&str>,
) -> Result<(), String> {
    let req = reqwest::Client::new()
        .put(asset_photo_url(base, tenant_id, id))
        .header(CONTENT_TYPE, photo.media_type)
        .body(photo.bytes);
    send(req, token).await?;
    Ok(())
}

pub async fn remove_asset_photo(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), String> {
    let req = reqwest::Client::new().delete(asset_photo_url(base, tenant_id, id));
    send(req, token).await?;
    Ok(())
}

pub async fn delete_asset(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), String> {
    let url = format!("{}/{}", tenant_assets_base(base, tenant_id), id);
    let resp = send_as(reqwest::Client::new().delete(&url), token)
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(());
    }
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    Ok(())
}

#[derive(Debug, Serialize)]
struct CreateUserRequest {
    email: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct LoginRequest {
    email: String,
    password: String,
}

#[derive(Debug, Serialize)]
struct CreateTenantRequest {
    name: String,
}

pub async fn create_user(base: &str, email: String, password: String) -> Result<UserDto, String> {
    let url = format!("{}/api/users", http_base(base));
    let body = CreateUserRequest { email, password };
    let resp = reqwest::Client::new()
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<UserDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

pub async fn login(base: &str, email: String, password: String) -> Result<LoginDto, String> {
    let url = format!("{}/api/login", http_base(base));
    let body = LoginRequest { email, password };
    let resp = reqwest::Client::new()
        .post(&url)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<LoginDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

pub async fn logout(base: &str, token: &str) -> Result<(), String> {
    let url = format!("{}/api/logout", http_base(base));
    let resp = send_as(reqwest::Client::new().post(&url), Some(token))
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    Ok(())
}

pub async fn list_my_tenants(base: &str, token: Option<&str>) -> Result<Vec<TenantDto>, String> {
    let url = format!("{}/api/me/tenants", http_base(base));
    let resp = send_as(reqwest::Client::new().get(&url), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<Vec<TenantDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

#[derive(Debug, Serialize)]
pub struct SearchTagsRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
}

#[derive(Debug, Serialize)]
struct EnsureTagRequest {
    name: String,
}

#[derive(Debug, Serialize)]
struct SetAssetTagsRequest {
    #[serde(default)]
    tag_ids: Vec<i64>,
}

/// List or prefix-search tags (POST body; extensible for future filters).
pub async fn search_tags(
    base: &str,
    tenant_id: i64,
    body: &SearchTagsRequest,
    token: Option<&str>,
) -> Result<Vec<TagDto>, String> {
    let url = tenant_tags_search_url(base, tenant_id);
    let resp = send_as(reqwest::Client::new().post(&url).json(body), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<Vec<TagDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

/// Create tag if missing; returns existing tag when name already exists.
pub async fn ensure_tag(
    base: &str,
    tenant_id: i64,
    name: String,
    token: Option<&str>,
) -> Result<TagDto, String> {
    let url = tenant_tags_url(base, tenant_id);
    let body = EnsureTagRequest { name };
    let resp = send_as(reqwest::Client::new().post(&url).json(&body), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<TagDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

/// Replace the asset’s tags with exactly `tag_ids` (order ignored by server).
pub async fn set_asset_tags(
    base: &str,
    tenant_id: i64,
    asset_id: i64,
    tag_ids: Vec<i64>,
    token: Option<&str>,
) -> Result<(), String> {
    let url = asset_tags_url(base, tenant_id, asset_id);
    let body = SetAssetTagsRequest { tag_ids };
    let resp = send_as(reqwest::Client::new().put(&url).json(&body), token)
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == reqwest::StatusCode::NO_CONTENT {
        return Ok(());
    }
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    Ok(())
}

pub async fn create_tenant(
    base: &str,
    name: String,
    token: Option<&str>,
) -> Result<TenantDto, String> {
    let url = format!("{}/api/tenants", http_base(base));
    let body = CreateTenantRequest { name };
    let resp = send_as(reqwest::Client::new().post(&url).json(&body), token)
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let wrapped: SuccessBody<TenantDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(wrapped.data)
}

async fn send(req: RequestBuilder, token: Option<&str>) -> Result<reqwest::Response, String> {
    let resp = send_as(req, token).await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    Ok(resp)
}

/// Slugs such as `assets.write`, for what the signed-in person may do in the workspace.
pub async fn list_permissions(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Vec<String>, String> {
    let url = format!("{}/api/tenants/{tenant_id}/permissions", http_base(base));
    let resp = send(reqwest::Client::new().get(url), token).await?;
    let body: SuccessBody<Vec<String>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Where AI assistants connect.
pub fn mcp_url(base: &str) -> String {
    format!("{}/mcp", http_base(base))
}

fn access_tokens_url(base: &str) -> String {
    format!("{}/api/me/access-tokens", http_base(base))
}

/// Newest first.
pub async fn list_access_tokens(
    base: &str,
    token: Option<&str>,
) -> Result<Vec<AccessTokenDto>, String> {
    let req = reqwest::Client::new().get(access_tokens_url(base));
    let resp = send(req, token).await?;
    let body: SuccessBody<Vec<AccessTokenDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn create_access_token(
    base: &str,
    name: String,
    access: TokenAccess,
    token: Option<&str>,
) -> Result<CreatedAccessTokenDto, String> {
    let body = CreateAccessTokenRequest { name, access };
    let req = reqwest::Client::new()
        .post(access_tokens_url(base))
        .json(&body);
    let resp = send(req, token).await?;
    let body: SuccessBody<CreatedAccessTokenDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Succeeds if it was already revoked, such as in another tab.
pub async fn revoke_access_token(base: &str, id: i64, token: Option<&str>) -> Result<(), String> {
    let url = format!("{}/{id}", access_tokens_url(base));
    let resp = with_bearer(reqwest::Client::new().delete(url), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
        return Err(map_api_error(resp).await);
    }
    Ok(())
}

/// Best first. Empty when there is no good match.
pub async fn suggest_locations(
    base: &str,
    tenant_id: i64,
    body: &SuggestLocationsRequest,
    token: Option<&str>,
) -> Result<Vec<LocationSuggestionDto>, String> {
    let url = format!(
        "{}/api/tenants/{tenant_id}/locations/suggestions",
        http_base(base)
    );
    let resp = send(reqwest::Client::new().post(&url).json(body), token).await?;
    let body: SuccessBody<Vec<LocationSuggestionDto>> =
        resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn list_drafts(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Vec<DraftDto>, String> {
    let req = reqwest::Client::new().get(tenant_drafts_url(base, tenant_id));
    let resp = send(req, token).await?;
    let body: SuccessBody<Vec<DraftDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// How many drafts and group photos are in the inbox, or `None` for someone who can't edit assets.
pub async fn inbox_size(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Option<usize>, String> {
    // Before the drafts, so a photo split in between is counted twice, not left out.
    let group_photos = count(tenant_group_photos_url(base, tenant_id), token).await?;
    let drafts = count(tenant_drafts_url(base, tenant_id), token).await?;
    Ok(group_photos.zip(drafts).map(|(a, b)| a + b))
}

async fn count(url: String, token: Option<&str>) -> Result<Option<usize>, String> {
    let resp = send_as(reqwest::Client::new().get(url), token)
        .await
        .map_err(|e| e.to_string())?;
    if resp.status() == StatusCode::FORBIDDEN {
        return Ok(None);
    }
    if !resp.status().is_success() {
        return Err(map_api_error(resp).await);
    }
    let body: SuccessBody<Vec<IgnoredAny>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(Some(body.data.len()))
}

pub async fn get_draft(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<DraftDto, DraftError> {
    let req = reqwest::Client::new().get(draft_url(base, tenant_id, id));
    let resp = send_about_draft(req, token).await?;
    let body: SuccessBody<DraftDto> = resp.json().await.map_err(DraftError::other)?;
    Ok(body.data)
}

/// Where each draft in the inbox would go if approved now.
pub async fn locate_drafts(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Vec<LocatedDraftDto>, String> {
    let url = format!("{}/locations", tenant_drafts_url(base, tenant_id));
    let resp = send(reqwest::Client::new().get(url), token).await?;
    let body: SuccessBody<Vec<LocatedDraftDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Uploads a photo to the inbox. One of several things becomes a group photo, or a draft if the host
/// has no model.
pub async fn add_photo(
    base: &str,
    tenant_id: i64,
    photo: Photo,
    location_id: Option<i64>,
    several_things: bool,
    token: Option<&str>,
) -> Result<(), String> {
    let location = location_id.map(|id| ("location_id", id.to_string()));
    let several = several_things.then(|| ("several_things", "true".to_string()));
    let query: Vec<_> = location.into_iter().chain(several).collect();
    let req = reqwest::Client::new()
        .post(tenant_drafts_url(base, tenant_id))
        .query(&query)
        .header(CONTENT_TYPE, photo.media_type)
        .body(photo.bytes);
    send(req, token).await?;
    Ok(())
}

pub async fn list_group_photos(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<Vec<GroupPhotoDto>, String> {
    let req = reqwest::Client::new().get(tenant_group_photos_url(base, tenant_id));
    let resp = send(req, token).await?;
    let body: SuccessBody<Vec<GroupPhotoDto>> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Asks for it to be split again after every automatic attempt failed. [`DraftError::AlreadyHandled`]
/// means it was split or discarded meanwhile.
pub async fn retry_group_photo(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), DraftError> {
    let url = format!("{}/{id}/retry", tenant_group_photos_url(base, tenant_id));
    let req = reqwest::Client::new().post(url);
    send_about_draft(req, token).await.map(|_| ())
}

/// [`DraftError::AlreadyHandled`] means it was split or discarded meanwhile.
pub async fn discard_group_photo(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), DraftError> {
    let url = format!("{}/{id}", tenant_group_photos_url(base, tenant_id));
    let req = reqwest::Client::new().delete(url);
    send_about_draft(req, token).await.map(|_| ())
}

#[derive(Debug, Deserialize)]
struct EditedDraftDto {
    revision: i64,
}

/// Returns the revision this made.
pub async fn edit_draft(
    base: &str,
    tenant_id: i64,
    id: i64,
    changes: &DraftChanges,
    token: Option<&str>,
) -> Result<i64, DraftError> {
    let req = reqwest::Client::new()
        .patch(draft_url(base, tenant_id, id))
        .json(changes);
    let resp = send_about_draft(req, token).await?;
    let body: SuccessBody<EditedDraftDto> = resp.json().await.map_err(DraftError::other)?;
    Ok(body.data.revision)
}

async fn send_about_draft(
    req: RequestBuilder,
    token: Option<&str>,
) -> Result<reqwest::Response, DraftError> {
    let resp = send_as(req, token).await.map_err(DraftError::other)?;
    match resp.status() {
        status if status.is_success() => Ok(resp),
        StatusCode::NOT_FOUND => Err(DraftError::AlreadyHandled(map_api_error(resp).await)),
        _ => Err(DraftError::Other(map_api_error(resp).await)),
    }
}

/// What a person saw when they approved a draft.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct DraftApproval {
    pub location_id: Option<i64>,
    pub revision: i64,
}

/// Turns the draft into an asset in the location shown, unless the draft has changed since.
pub async fn approve_draft(
    base: &str,
    tenant_id: i64,
    id: i64,
    approval: DraftApproval,
    token: Option<&str>,
) -> Result<AssetDto, DraftError> {
    let req = reqwest::Client::new()
        .post(format!("{}/approve", draft_url(base, tenant_id, id)))
        .json(&approval);
    let resp = send_about_draft(req, token).await?;
    let body: SuccessBody<AssetDto> = resp.json().await.map_err(DraftError::other)?;
    Ok(body.data)
}

pub async fn discard_draft(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), DraftError> {
    let req = reqwest::Client::new().delete(draft_url(base, tenant_id, id));
    send_about_draft(req, token).await.map(|_| ())
}

/// Turns the draft's photo a quarter clockwise.
pub async fn rotate_draft_photo(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), DraftError> {
    let url = format!("{}/rotate", draft_photo_url(base, tenant_id, id));
    let req = reqwest::Client::new().post(url);
    send_about_draft(req, token).await.map(|_| ())
}

/// Asks for details again after every automatic attempt failed.
pub async fn retry_draft(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), DraftError> {
    let url = format!("{}/retry", draft_url(base, tenant_id, id));
    let req = reqwest::Client::new().post(url);
    send_about_draft(req, token).await.map(|_| ())
}

/// Retries every failed draft and group photo in the inbox.
pub async fn retry_failed(base: &str, tenant_id: i64, token: Option<&str>) -> Result<(), String> {
    let url = format!("{}/retry", tenant_drafts_url(base, tenant_id));
    send(reqwest::Client::new().post(url), token)
        .await
        .map(|_| ())
}

pub async fn fetch_photo(url: &str, token: Option<&str>) -> Result<Photo, String> {
    let resp = send(reqwest::Client::new().get(url), token).await?;
    let media_type = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    Ok(Photo {
        media_type,
        bytes: bytes.into(),
    })
}

pub async fn fetch_features(base: &str, token: Option<&str>) -> Result<FeaturesDto, String> {
    let url = format!("{}/api/features", http_base(base));
    let resp = send(reqwest::Client::new().get(url), token).await?;
    let body: SuccessBody<FeaturesDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Asks the host's model for details based on typed text. Saves nothing.
pub async fn suggest_details(
    base: &str,
    tenant_id: i64,
    body: &SuggestDetailsRequest,
    token: Option<&str>,
) -> Result<SuggestedDetailsDto, String> {
    let url = format!("{}/api/tenants/{tenant_id}/suggestions", http_base(base));
    let resp = send(reqwest::Client::new().post(url).json(body), token).await?;
    let body: SuccessBody<SuggestedDetailsDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Asks the host's model how to improve an asset, from its photo or its text. Saves nothing.
pub async fn suggest_for_asset(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<AssetImprovementsDto, String> {
    let url = format!("{}/{id}/suggestions", tenant_assets_base(base, tenant_id));
    let resp = send(reqwest::Client::new().post(url), token).await?;
    let body: SuccessBody<AssetImprovementsDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

pub async fn list_tag_reviews(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<TagReviewsDto, String> {
    let req = reqwest::Client::new().get(tag_reviews_url(base, tenant_id));
    let resp = send(req, token).await?;
    let body: SuccessBody<TagReviewsDto> = resp.json().await.map_err(|e| e.to_string())?;
    Ok(body.data)
}

/// Asks the host's model for tags for every asset in the workspace, in the background.
pub async fn start_tag_reviews(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<(), String> {
    let req = reqwest::Client::new().post(tag_reviews_url(base, tenant_id));
    send(req, token).await.map(|_| ())
}

/// Keeps the suggestions that are ready.
pub async fn stop_tag_reviews(
    base: &str,
    tenant_id: i64,
    token: Option<&str>,
) -> Result<(), String> {
    let req = reqwest::Client::new().delete(tag_reviews_url(base, tenant_id));
    send(req, token).await.map(|_| ())
}

pub async fn accept_tag_review(
    base: &str,
    tenant_id: i64,
    id: i64,
    tags: &[String],
    token: Option<&str>,
) -> Result<(), String> {
    let url = format!("{}/{id}/accept", tag_reviews_url(base, tenant_id));
    let body = serde_json::json!({ "tags": tags });
    send(reqwest::Client::new().post(url).json(&body), token)
        .await
        .map(|_| ())
}

pub async fn dismiss_tag_review(
    base: &str,
    tenant_id: i64,
    id: i64,
    token: Option<&str>,
) -> Result<(), String> {
    let url = format!("{}/{id}", tag_reviews_url(base, tenant_id));
    send(reqwest::Client::new().delete(url), token)
        .await
        .map(|_| ())
}
