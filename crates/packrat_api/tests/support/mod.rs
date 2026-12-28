#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::response::Response;
use http_body_util::BodyExt;
use packrat_api::{AppState, Progress, QueueWorker, build_app};
use packrat_application::*;
use packrat_domain::PermissionSlug;
use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::aggregates::user_session::{TokenHash, UserSession};
use packrat_domain::asset::{AssetId, AssetTimestamp, NewAsset};
use packrat_domain::draft::{Draft, DraftDetails, DraftEdits, DraftId, DraftRevision, DraftState};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::{Tenant, TenantId, TenantName};
use packrat_domain::user::{Email, PasswordHash, User, UserId};
use packrat_infrastructure::BlockingPasswordHasher;
use serde_json::Value;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tower::ServiceExt;

struct StoredClaim {
    draft: DraftId,
    token: i64,
    renewed: Instant,
}

#[derive(Default)]
pub struct InMemory {
    users: Mutex<Vec<User>>,
    sessions: Mutex<Vec<UserSession>>,
    assets: Mutex<Vec<AssetWithTags>>,
    tags: Mutex<Vec<Tag>>,
    drafts: Mutex<Vec<Draft>>,
    claim: Mutex<Option<StoredClaim>>,
    /// When each draft may next be claimed.
    due: Mutex<HashMap<DraftId, Instant>>,
    photos: Mutex<Vec<(PhotoId, TenantId, Photo)>>,
    last_id: AtomicI64,
    hide_users_from_queries: AtomicBool,
    database_down: AtomicBool,
    refuse_results: AtomicBool,
    denied: Mutex<Vec<PermissionSlug>>,
}

pub const DATABASE_ERROR: &str = "connection to 10.0.0.5 refused";

impl InMemory {
    /// Fails every user, asset, tag, draft and photo operation. Sessions and permissions keep working.
    pub fn take_database_down(&self) {
        self.database_down.store(true, Ordering::Relaxed);
    }

    pub fn bring_database_back(&self) {
        self.database_down.store(false, Ordering::Relaxed);
    }

    /// Fails to store suggested details, as Postgres does for text it can't hold.
    pub fn refuse_results(&self) {
        self.refuse_results.store(true, Ordering::Relaxed);
    }

    pub fn deny(&self, permission: PermissionSlug) {
        self.denied.lock().unwrap().push(permission);
    }

    fn check<E>(&self, error: impl FnOnce(String) -> E) -> Result<(), E> {
        if self.database_down.load(Ordering::Relaxed) {
            return Err(error(DATABASE_ERROR.into()));
        }
        Ok(())
    }

    fn next_id(&self) -> i64 {
        self.last_id.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn with_author(&self, draft: Draft) -> Option<DraftWithAuthor> {
        let users = self.users.lock().unwrap();
        let author = users.iter().find(|u| u.id == draft.added_by)?.email.clone();
        Some(DraftWithAuthor { draft, author })
    }

    fn requeue_if_failed(&self, draft: &mut Draft) {
        if draft.state == DraftState::Failed {
            draft.state = DraftState::Waiting;
            draft.attempts = 0;
            draft.model_problem = None;
            self.due.lock().unwrap().insert(draft.id, Instant::now());
        }
    }

    fn active_assets(&self, tenant_id: TenantId) -> Vec<AssetWithTags> {
        let assets = self.assets.lock().unwrap();
        assets
            .iter()
            .filter(|a| a.asset.tenant_id == tenant_id && !a.asset.is_deleted())
            .cloned()
            .collect()
    }

    fn insert_asset(
        &self,
        tenant_id: TenantId,
        new_asset: NewAsset,
        photo: Option<PhotoId>,
    ) -> Result<AssetWithTags, AssetCommandError> {
        let mut assets = self.assets.lock().unwrap();
        if let Some(parent) = new_asset.parent {
            check_parent(&assets, tenant_id, parent)?;
        }
        let id = AssetId::from(assets.len() as i64 + 1);
        let mut tags: Vec<Tag> = Vec::new();
        for name in &new_asset.tags {
            let tag = self.find_or_create_tag(tenant_id, name);
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags.sort_by_key(|tag| tag.name.normalized());
        let asset = new_asset.into_asset(id, tenant_id, photo, AssetTimestamp::now());
        let created = AssetWithTags::new(asset, tags);
        assets.push(created.clone());
        Ok(created)
    }

    fn find_or_create_tag(&self, tenant_id: TenantId, name: &TagName) -> Tag {
        let mut tags = self.tags.lock().unwrap();
        let existing = tags
            .iter()
            .find(|t| t.tenant_id == tenant_id && t.name.normalized() == name.normalized());
        if let Some(tag) = existing {
            return tag.clone();
        }
        let id = TagId::from(tags.len() as i64 + 1);
        let tag = Tag::new(id, tenant_id, name.clone());
        tags.push(tag.clone());
        tag
    }

    /// Makes email lookups miss, as they do when two signups race.
    pub fn hide_users_from_queries(&self) {
        self.hide_users_from_queries.store(true, Ordering::Relaxed);
    }
}

type ModelReply = Result<SuggestedDetails, DetailSuggestionError>;

/// Stands in for the host's model. Until it has a reply it does not answer.
#[derive(Default)]
pub struct FakeModel {
    reply: Mutex<Option<ModelReply>>,
    replied: Notify,
    asked: Mutex<Vec<(SuggestionSource, Vec<String>)>>,
    panics: bool,
}

impl FakeModel {
    pub fn replying(reply: ModelReply) -> Arc<Self> {
        Arc::new(Self {
            reply: Mutex::new(Some(reply)),
            ..Self::default()
        })
    }

    pub fn panicking() -> Arc<Self> {
        Arc::new(Self {
            panics: true,
            ..Self::default()
        })
    }

    pub fn never_replying() -> Arc<Self> {
        Arc::default()
    }

    /// Answers requests under way and later ones.
    pub fn reply(&self, reply: ModelReply) {
        *self.reply.lock().unwrap() = Some(reply);
        self.replied.notify_waiters();
    }

    /// The sources and tag names received so far.
    pub fn asked(&self) -> Vec<(SuggestionSource, Vec<String>)> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl DetailSuggestionPort for FakeModel {
    async fn suggest_details(
        &self,
        source: &SuggestionSource,
        known_tags: &[TagName],
    ) -> ModelReply {
        let tags = known_tags.iter().cloned().map(String::from).collect();
        self.asked.lock().unwrap().push((source.clone(), tags));
        assert!(!self.panics, "the model adapter broke");
        loop {
            let replied = self.replied.notified();
            if let Some(reply) = self.reply.lock().unwrap().clone() {
                return reply;
            }
            replied.await;
        }
    }
}

pub struct TestApp {
    pub store: Arc<InMemory>,
    router: Router,
    state: AppState,
    stop: watch::Sender<bool>,
}

impl TestApp {
    pub fn new() -> Self {
        Self::build(true, &[], None)
    }

    pub fn with_signup_disabled() -> Self {
        Self::build(false, &[], None)
    }

    pub fn with_cors_origins(origins: &[&'static str]) -> Self {
        Self::build(true, origins, None)
    }

    pub fn with_model(model: Arc<FakeModel>) -> Self {
        Self::build(true, &[], Some(model))
    }

    /// The same stored data after the host restarts the server with another model setting.
    pub fn restarted(&self, model: Option<Arc<FakeModel>>) -> Self {
        Self::over(self.store.clone(), true, &[], model)
    }

    /// Runs the worker for one draft. Returns whether there was one to process.
    pub async fn process_next_draft(&self) -> bool {
        QueueWorker::new(&self.state)
            .process_next(&mut self.stop.subscribe())
            .await
            .unwrap()
            != Progress::NothingWaiting
    }

    /// Runs the worker as the server does, until [`Self::stop_worker`].
    pub fn run_worker(&self) -> impl Future<Output = ()> + use<> {
        QueueWorker::new(&self.state).run(self.stop.subscribe())
    }

    /// Tells the worker the server is shutting down.
    pub fn stop_worker(&self) {
        self.stop.send_replace(true);
    }

    fn build(
        signup_enabled: bool,
        cors_origins: &[&'static str],
        model: Option<Arc<FakeModel>>,
    ) -> Self {
        Self::over(Arc::default(), signup_enabled, cors_origins, model)
    }

    fn over(
        store: Arc<InMemory>,
        signup_enabled: bool,
        cors_origins: &[&'static str],
        model: Option<Arc<FakeModel>>,
    ) -> Self {
        let state = AppState {
            readiness: store.clone(),
            command: store.clone(),
            query: store.clone(),
            user_command: store.clone(),
            user_query: store.clone(),
            user_session_command: store.clone(),
            user_session_query: store.clone(),
            tenant_command: store.clone(),
            tenant_query: store.clone(),
            authorization: store.clone(),
            tag_command: store.clone(),
            tag_query: store.clone(),
            draft_command: store.clone(),
            draft_query: store.clone(),
            queue: store.clone(),
            photo_query: store.clone(),
            password_hasher: Arc::new(BlockingPasswordHasher::new(4)),
            model: model.map(|m| m as Arc<dyn DetailSuggestionPort>),
            signup_enabled,
        };
        Self {
            store,
            state: state.clone(),
            stop: watch::Sender::new(false),
            router: build_app(
                state,
                None,
                cors_origins
                    .iter()
                    .copied()
                    .map(HeaderValue::from_static)
                    .collect(),
            ),
        }
    }

    pub fn sign_in(&self) -> String {
        let (hash, token) = TokenHash::generate();
        let session = UserSession::new(hash, UserId::from(1), 1);
        self.store.sessions.lock().unwrap().push(session);
        token
    }

    pub async fn respond(&self, request: Request<Body>) -> Response {
        self.router.clone().oneshot(request).await.unwrap()
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.send(Method::POST, path, None, body).await
    }

    pub async fn send(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        body: Value,
    ) -> (StatusCode, Value) {
        let body = Body::from(body.to_string());
        let (status, _, bytes) = self
            .send_raw(method, path, token, "application/json", body)
            .await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    pub async fn send_raw(
        &self,
        method: Method,
        path: &str,
        token: Option<&str>,
        content_type: &str,
        body: Body,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::CONTENT_TYPE, content_type);
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let response = self.respond(request.body(body).unwrap()).await;
        let (parts, body) = response.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        (parts.status, parts.headers, bytes.to_vec())
    }
}

#[async_trait]
impl UserCommandPort for InMemory {
    async fn create_user(
        &self,
        email: Email,
        password: PasswordHash,
    ) -> Result<User, UserCommandError> {
        self.check(UserCommandError::Persist)?;
        let mut users = self.users.lock().unwrap();
        let email = Email::from(email.as_str().to_lowercase());
        if users.iter().any(|u| u.email == email) {
            return Err(UserCommandError::DuplicateEmail);
        }
        let now = AssetTimestamp::now();
        let user = User::new(
            UserId::from(users.len() as i64 + 1),
            email,
            password,
            now,
            now,
        );
        users.push(user.clone());
        Ok(user)
    }
}

#[async_trait]
impl UserQueryPort for InMemory {
    async fn get_user_by_id(&self, id: UserId) -> Result<Option<User>, UserQueryError> {
        self.check(UserQueryError::Infrastructure)?;
        let users = self.users.lock().unwrap();
        Ok(users.iter().find(|u| u.id == id).cloned())
    }

    async fn get_user_by_email(&self, email: &Email) -> Result<Option<User>, UserQueryError> {
        self.check(UserQueryError::Infrastructure)?;
        if self.hide_users_from_queries.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let email = Email::from(email.as_str().to_lowercase());
        let users = self.users.lock().unwrap();
        Ok(users.iter().find(|u| u.email == email).cloned())
    }
}

#[async_trait]
impl UserSessionCommandPort for InMemory {
    async fn save(&self, session: UserSession) -> Result<(), UserSessionCommandError> {
        self.sessions.lock().unwrap().push(session);
        Ok(())
    }

    async fn delete_by_token(&self, token: TokenHash) -> Result<(), UserSessionCommandError> {
        self.sessions
            .lock()
            .unwrap()
            .retain(|s| s.token_hash != token);
        Ok(())
    }

    async fn delete_all_for_user(&self, user_id: UserId) -> Result<(), UserSessionCommandError> {
        self.sessions
            .lock()
            .unwrap()
            .retain(|s| s.user_id != user_id);
        Ok(())
    }
}

#[async_trait]
impl UserSessionQueryPort for InMemory {
    async fn get_by_token(
        &self,
        token: &TokenHash,
    ) -> Result<Option<UserSession>, UserSessionQueryError> {
        let sessions = self.sessions.lock().unwrap();
        Ok(sessions.iter().find(|s| s.token_hash == *token).cloned())
    }
}

#[async_trait]
impl ReadinessPort for InMemory {
    async fn check_database(&self) -> Result<(), String> {
        Ok(())
    }
}

#[async_trait]
impl TenantCommandPort for InMemory {
    async fn create_tenant(&self, _: UserId, _: TenantName) -> Result<Tenant, TenantCommandError> {
        unimplemented!()
    }
}

#[async_trait]
impl TenantMembershipQueryPort for InMemory {
    async fn list_tenants_for_user(&self, _: UserId) -> Result<Vec<Tenant>, String> {
        unimplemented!()
    }
}

#[async_trait]
impl AuthorizationQueryPort for InMemory {
    async fn user_has_permission(
        &self,
        _: UserId,
        _: TenantId,
        permission: PermissionSlug,
    ) -> Result<bool, String> {
        Ok(!self.denied.lock().unwrap().contains(&permission))
    }
}

fn check_parent(
    assets: &[AssetWithTags],
    tenant_id: TenantId,
    parent: AssetId,
) -> Result<(), AssetCommandError> {
    let parent = assets
        .iter()
        .map(|a| &a.asset)
        .find(|a| a.id == parent && !a.is_deleted())
        .ok_or(AssetCommandError::ParentNotFound)?;
    if parent.tenant_id != tenant_id {
        return Err(AssetCommandError::ParentInAnotherTenant);
    }
    if !parent.is_container {
        return Err(AssetCommandError::ParentNotAContainer);
    }
    Ok(())
}

#[async_trait]
impl AssetCommandPort for InMemory {
    async fn create_asset(
        &self,
        tenant_id: TenantId,
        new_asset: NewAsset,
    ) -> Result<AssetWithTags, AssetCommandError> {
        self.check(AssetCommandError::Persist)?;
        self.insert_asset(tenant_id, new_asset, None)
    }

    async fn update_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        changes: PartialAsset,
    ) -> Result<(), AssetCommandError> {
        self.check(AssetCommandError::Persist)?;
        let mut assets = self.assets.lock().unwrap();
        let find = |id| {
            assets
                .iter()
                .map(|a| &a.asset)
                .find(|a| a.id == id && !a.is_deleted())
        };
        if let Some(Some(parent)) = changes.parent {
            check_parent(&assets, tenant_id, parent)?;
            let mut ancestor = Some(parent);
            while let Some(current) = ancestor {
                if current == id {
                    return Err(AssetCommandError::ParentInsideAsset);
                }
                ancestor = find(current).and_then(|a| a.parent);
            }
        }
        let holds_assets = assets
            .iter()
            .any(|a| a.asset.parent == Some(id) && !a.asset.is_deleted());
        let AssetWithTags { asset, tags } = assets
            .iter_mut()
            .find(|a| a.asset.id == id && a.asset.tenant_id == tenant_id && !a.asset.is_deleted())
            .ok_or(AssetCommandError::NotFound)?;
        if !changes.expected.matches(&asset.description, asset.parent) {
            return Err(AssetCommandError::ChangedMeanwhile);
        }
        if changes.is_container == Some(false) && holds_assets {
            return Err(AssetCommandError::ContainerNotEmpty);
        }
        for name in &changes.add_tags {
            let tag = self.find_or_create_tag(tenant_id, name);
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags.sort_by_key(|tag| tag.name.normalized());
        asset.apply_partial(changes);
        Ok(())
    }

    async fn delete_asset(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<(), AssetCommandError> {
        self.check(AssetCommandError::Persist)?;
        let active = self.active_assets(tenant_id);
        if active.iter().any(|a| a.asset.parent == Some(id)) {
            return Err(AssetCommandError::HasChildren);
        }
        if !active.iter().any(|a| a.asset.id == id) {
            return Err(AssetCommandError::NotFound);
        }
        let mut assets = self.assets.lock().unwrap();
        assets
            .iter_mut()
            .filter(|a| a.asset.id == id)
            .for_each(|a| a.asset.mark_as_deleted());
        Ok(())
    }
}

#[async_trait]
impl AssetQueryPort for InMemory {
    async fn get_asset_by_id(
        &self,
        tenant_id: TenantId,
        id: AssetId,
    ) -> Result<Option<AssetWithTags>, AssetQueryError> {
        self.check(AssetQueryError::Infrastructure)?;
        let assets = self.active_assets(tenant_id);
        Ok(assets.into_iter().find(|a| a.asset.id == id))
    }

    async fn list_active_assets(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        self.check(AssetQueryError::Infrastructure)?;
        Ok(self.active_assets(tenant_id))
    }

    async fn search_assets(
        &self,
        tenant_id: TenantId,
        query: &AssetSearchQuery,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        self.check(AssetQueryError::Infrastructure)?;
        let mut assets = self.active_assets(tenant_id);
        assets.retain(|a| {
            let name = a.asset.name.as_str();
            let description = a.asset.description.as_ref().map(|d| d.as_str());
            let contains = |field: &str, n: &str| field.to_lowercase().contains(&n.to_lowercase());
            query.name.as_deref().is_none_or(|n| name == n)
                && query.fuzzyname.as_deref().is_none_or(|n| contains(name, n))
                && query.text.as_deref().is_none_or(|n| {
                    contains(name, n) || description.is_some_and(|d| contains(d, n))
                })
        });
        Ok(assets)
    }

    async fn list_child_assets(
        &self,
        tenant_id: TenantId,
        parent_id: AssetId,
    ) -> Result<Vec<AssetWithTags>, AssetQueryError> {
        self.check(AssetQueryError::Infrastructure)?;
        let mut assets = self.active_assets(tenant_id);
        assets.retain(|a| a.asset.parent == Some(parent_id));
        Ok(assets)
    }
}

#[async_trait]
impl TagCommandPort for InMemory {
    async fn ensure_tag(&self, tenant_id: TenantId, name: TagName) -> Result<Tag, TagCommandError> {
        self.check(TagCommandError::Persist)?;
        Ok(self.find_or_create_tag(tenant_id, &name))
    }

    async fn set_asset_tags(
        &self,
        tenant_id: TenantId,
        asset_id: AssetId,
        tag_ids: Vec<TagId>,
    ) -> Result<(), TagCommandError> {
        self.check(TagCommandError::Persist)?;
        let mut assets = self.assets.lock().unwrap();
        let asset = assets
            .iter_mut()
            .find(|a| a.asset.id == asset_id)
            .ok_or(TagCommandError::AssetNotFound)?;
        if asset.asset.tenant_id != tenant_id {
            return Err(TagCommandError::AssetInAnotherTenant);
        }
        let tags = self.tags.lock().unwrap();
        asset.tags = tag_ids
            .into_iter()
            .map(|id| {
                tags.iter()
                    .find(|t| t.id == id && t.tenant_id == tenant_id)
                    .cloned()
                    .ok_or(TagCommandError::TagNotFound)
            })
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}

#[async_trait]
impl TagQueryPort for InMemory {
    async fn list_tags(
        &self,
        tenant_id: TenantId,
        prefix: Option<&str>,
    ) -> Result<Vec<Tag>, TagQueryError> {
        self.check(TagQueryError::Infrastructure)?;
        let prefix = prefix.unwrap_or_default().to_lowercase();
        let mut tags = self.tags.lock().unwrap().clone();
        tags.retain(|t| t.tenant_id == tenant_id && t.name.normalized().starts_with(&prefix));
        Ok(tags)
    }
}

#[async_trait]
impl DraftCommandPort for InMemory {
    async fn add_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        details: DraftDetails,
        state: DraftState,
    ) -> Result<DraftWithAuthor, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        if let Some(location) = details.location {
            check_parent(&self.assets.lock().unwrap(), tenant_id, location)?;
        }
        let draft = Draft {
            id: DraftId::from(self.next_id()),
            tenant_id,
            photo_id: PhotoId::from(self.next_id()),
            added_by,
            created: AssetTimestamp::now(),
            state,
            attempts: 0,
            model_problem: None,
            revision: DraftRevision::FIRST,
            details,
        };
        let added = self
            .with_author(draft.clone())
            .ok_or_else(|| DraftCommandError::Persist("unknown user".into()))?;
        let mut photos = self.photos.lock().unwrap();
        photos.push((draft.photo_id, tenant_id, photo));
        self.due.lock().unwrap().insert(draft.id, Instant::now());
        self.drafts.lock().unwrap().push(draft);
        Ok(added)
    }

    async fn edit_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        edits: DraftEdits,
    ) -> Result<DraftRevision, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter_mut()
            .find(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(DraftCommandError::NotFound)?;
        if let Some(Some(location)) = edits.location {
            check_parent(&self.assets.lock().unwrap(), tenant_id, location)?;
        }
        draft.details.edit(edits);
        draft.revision = draft.revision.next();
        Ok(draft.revision)
    }

    async fn approve_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        approval: DraftApproval,
    ) -> Result<AssetWithTags, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let index = drafts
            .iter()
            .position(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(DraftCommandError::NotFound)?;
        let mut draft = drafts[index].clone();
        if approval.revision.is_some_and(|seen| seen != draft.revision) {
            return Err(DraftCommandError::ChangedMeanwhile);
        }
        if let Some(location) = approval.location {
            draft.details.location = location;
        }
        let new_asset = draft
            .details
            .into_new_asset()
            .ok_or(DraftCommandError::NameMissing)?;
        let approved = self.insert_asset(tenant_id, new_asset, Some(draft.photo_id))?;
        drafts.remove(index);
        Ok(approved)
    }

    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter_mut()
            .find(|d| d.tenant_id == tenant_id && d.id == id)
            .ok_or(DraftCommandError::NotFound)?;
        self.requeue_if_failed(draft);
        Ok(())
    }

    async fn retry_failed_drafts(&self, tenant_id: TenantId) -> Result<(), DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        for draft in drafts.iter_mut().filter(|d| d.tenant_id == tenant_id) {
            self.requeue_if_failed(draft);
        }
        Ok(())
    }

    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let index = drafts
            .iter()
            .position(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(DraftCommandError::NotFound)?;
        let photo_id = drafts.remove(index).photo_id;
        let assets = self.assets.lock().unwrap();
        let in_use = drafts.iter().any(|d| d.photo_id == photo_id)
            || assets.iter().any(|a| a.asset.photo == Some(photo_id));
        if !in_use {
            self.photos.lock().unwrap().retain(|p| p.0 != photo_id);
        }
        Ok(())
    }
}

#[async_trait]
impl QueuePort for InMemory {
    async fn claim_next(&self) -> Result<Option<QueueClaim>, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut claim = self.claim.lock().unwrap();
        if claim.is_some() {
            return Ok(None);
        }
        let mut drafts = self.drafts.lock().unwrap();
        let due = self.due.lock().unwrap();
        let next = drafts
            .iter_mut()
            .filter(|d| d.state == DraftState::Waiting && due[&d.id] <= Instant::now())
            .min_by_key(|d| (due[&d.id], i64::from(d.id)));
        Ok(next.map(|draft| {
            draft.attempts += 1;
            draft.state = DraftState::Processing;
            let token = self.next_id();
            *claim = Some(StoredClaim {
                draft: draft.id,
                token,
                renewed: Instant::now(),
            });
            QueueClaim {
                entry: QueueEntry::Draft(draft.clone()),
                token,
            }
        }))
    }

    async fn renew_claim(&self, claim: &QueueClaim) -> Result<bool, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut stored = self.claim.lock().unwrap();
        let held = stored.as_mut().filter(|held| held.token == claim.token);
        Ok(held.map(|held| held.renewed = Instant::now()).is_some())
    }

    async fn take_over_claim(
        &self,
        silence: Duration,
    ) -> Result<Option<QueueClaim>, DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        let mut stored = self.claim.lock().unwrap();
        let Some(held) = stored.as_mut().filter(|c| c.renewed.elapsed() >= silence) else {
            return Ok(None);
        };
        let drafts = self.drafts.lock().unwrap();
        let Some(draft) = drafts.iter().find(|d| d.id == held.draft).cloned() else {
            *stored = None;
            return Ok(None);
        };
        held.token = self.next_id();
        held.renewed = Instant::now();
        Ok(Some(QueueClaim {
            entry: QueueEntry::Draft(draft),
            token: held.token,
        }))
    }

    async fn finish(
        &self,
        claim: &QueueClaim,
        outcome: QueueOutcome,
    ) -> Result<(), DraftCommandError> {
        self.check(DraftCommandError::Persist)?;
        if matches!(outcome, QueueOutcome::DraftReady(Some(_)))
            && self.refuse_results.load(Ordering::Relaxed)
        {
            return Err(DraftCommandError::Persist("invalid byte sequence".into()));
        }
        let QueueEntry::Draft(draft) = &claim.entry;
        let mut stored = self.claim.lock().unwrap();
        if stored.as_ref().map(|held| held.token) != Some(claim.token) {
            return Ok(());
        }
        *stored = None;
        let mut drafts = self.drafts.lock().unwrap();
        if let Some(stored) = drafts.iter_mut().find(|d| d.id == draft.id) {
            stored.state = outcome.draft_state();
            match outcome {
                QueueOutcome::DraftReady(suggested) => {
                    stored.model_problem = None;
                    let before = stored.details.clone();
                    if let Some(suggested) = suggested {
                        stored.details.fill_unedited(suggested.into());
                    }
                    if stored.details != before {
                        stored.revision = stored.revision.next();
                    }
                }
                QueueOutcome::Failed(failure) => {
                    stored.model_problem = None;
                    if let Some(delay) = failure.retry_after {
                        let due = Instant::now() + delay;
                        self.due.lock().unwrap().insert(draft.id, due);
                    }
                }
                QueueOutcome::Postponed(problem) => {
                    stored.model_problem = Some(problem);
                    stored.attempts -= 1;
                }
                QueueOutcome::Interrupted => stored.attempts -= 1,
            }
        }
        Ok(())
    }
}

#[async_trait]
impl DraftQueryPort for InMemory {
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, DraftQueryError> {
        self.check(DraftQueryError::Infrastructure)?;
        let drafts = self.drafts.lock().unwrap();
        Ok(drafts
            .iter()
            .filter(|d| d.tenant_id == tenant_id)
            .filter_map(|d| self.with_author(d.clone()))
            .collect())
    }

    async fn get_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<Option<DraftWithAuthor>, DraftQueryError> {
        self.check(DraftQueryError::Infrastructure)?;
        let drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter()
            .find(|d| d.id == id && d.tenant_id == tenant_id);
        Ok(draft.cloned().and_then(|d| self.with_author(d)))
    }
}

#[async_trait]
impl PhotoQueryPort for InMemory {
    async fn get_photo(
        &self,
        tenant_id: TenantId,
        id: PhotoId,
    ) -> Result<Option<Photo>, PhotoQueryError> {
        self.check(PhotoQueryError::Infrastructure)?;
        let photos = self.photos.lock().unwrap();
        let found = photos.iter().find(|p| p.0 == id && p.1 == tenant_id);
        Ok(found.map(|p| p.2.clone()))
    }
}
