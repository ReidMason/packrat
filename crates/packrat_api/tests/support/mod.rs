#![allow(dead_code)]

use std::collections::HashMap;
use std::path::PathBuf;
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
use packrat_domain::access_token::{AccessToken, AccessTokenId, NewAccessToken};
use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::aggregates::user_session::{TokenHash, UserSession};
use packrat_domain::asset::{AssetId, AssetTimestamp, NewAsset};
use packrat_domain::draft::{Draft, DraftDetails, DraftEdits, DraftId, DraftRevision, DraftState};
use packrat_domain::group_photo::{GroupPhoto, GroupPhotoId, GroupPhotoState};
use packrat_domain::photo::{Photo, PhotoId};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tag_review::{TagReview, TagReviewId, TagReviewState};
use packrat_domain::tenant::{Tenant, TenantId, TenantName};
use packrat_domain::user::{Email, PasswordHash, User, UserId};
use packrat_infrastructure::{BlockingPasswordHasher, BlockingPhotoEditor};
use serde_json::{Value, json};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tower::ServiceExt;

pub mod home;

type EntryKey = (&'static str, i64);

fn draft_key(id: DraftId) -> EntryKey {
    (EntryKind::Draft.as_str(), id.into())
}

fn group_photo_key(id: GroupPhotoId) -> EntryKey {
    (EntryKind::GroupPhoto.as_str(), id.into())
}

fn tag_review_key(id: TagReviewId) -> EntryKey {
    (EntryKind::TagReview.as_str(), id.into())
}

struct StoredClaim {
    entry: EntryKey,
    token: i64,
    renewed: Instant,
}

struct Workspace {
    tenant: Tenant,
    members: HashMap<UserId, Vec<PermissionSlug>>,
}

#[derive(Default)]
pub struct InMemory {
    workspaces: Mutex<Vec<Workspace>>,
    users: Mutex<Vec<User>>,
    sessions: Mutex<Vec<UserSession>>,
    access_tokens: Mutex<Vec<(TokenHash, AccessToken)>>,
    assets: Mutex<Vec<AssetWithTags>>,
    tags: Mutex<Vec<Tag>>,
    drafts: Mutex<Vec<Draft>>,
    group_photos: Mutex<Vec<GroupPhoto>>,
    tag_reviews: Mutex<Vec<TagReview>>,
    claim: Mutex<Option<StoredClaim>>,
    /// When each queue entry may next be claimed.
    due: Mutex<HashMap<EntryKey, Instant>>,
    photos: Mutex<Vec<(PhotoId, TenantId, Photo)>>,
    last_id: AtomicI64,
    /// Separate, as in Postgres, so a group photo and a draft can have the same id.
    last_group_photo_id: AtomicI64,
    hide_users_from_queries: AtomicBool,
    database_down: AtomicBool,
    database_down_after_edit: AtomicBool,
    refuse_results: AtomicBool,
    denied: Mutex<Vec<PermissionSlug>>,
}

pub const DATABASE_ERROR: &str = "connection to 10.0.0.5 refused";

impl InMemory {
    /// Fails every user, workspace, asset, tag, draft, group photo and photo operation. Sessions and permissions keep working.
    pub fn take_database_down(&self) {
        self.database_down.store(true, Ordering::Relaxed);
    }

    /// Saves the next edit to an asset, then fails as `take_database_down` does.
    pub fn take_database_down_after_next_edit(&self) {
        self.database_down_after_edit.store(true, Ordering::Relaxed);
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

    /// Until a test adds a workspace, everyone may do everything in any workspace ID.
    pub fn add_workspace(&self, name: &str) -> TenantId {
        let mut workspaces = self.workspaces.lock().unwrap();
        let id = TenantId::from(workspaces.len() as i64 + 1);
        let now = AssetTimestamp::now();
        workspaces.push(Workspace {
            tenant: Tenant::new(id, TenantName::from(name), now, now),
            members: HashMap::new(),
        });
        id
    }

    /// Adds a member, or changes what an existing one may do.
    pub fn set_member(&self, workspace: TenantId, user: UserId, permissions: &[PermissionSlug]) {
        let mut workspaces = self.workspaces.lock().unwrap();
        let found = workspaces.iter_mut().find(|w| w.tenant.id == workspace);
        let members = &mut found.unwrap().members;
        members.insert(user, permissions.to_vec());
    }

    pub fn revoke_access_tokens(&self, user: UserId) {
        let mut tokens = self.access_tokens.lock().unwrap();
        for (_, token) in tokens.iter_mut().filter(|(_, t)| t.user_id == user) {
            token.revoked = Some(AssetTimestamp::now());
        }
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

    fn insert_draft(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo_id: PhotoId,
        details: DraftDetails,
        state: DraftState,
    ) -> Draft {
        let draft = Draft {
            id: DraftId::from(self.next_id()),
            tenant_id,
            photo_id,
            added_by,
            created: AssetTimestamp::now(),
            state,
            attempts: 0,
            model_problem: None,
            revision: DraftRevision::FIRST,
            details,
        };
        let mut due = self.due.lock().unwrap();
        due.insert(draft_key(draft.id), Instant::now());
        self.drafts.lock().unwrap().push(draft.clone());
        draft
    }

    fn insert_photo(&self, tenant_id: TenantId, photo: Photo) -> PhotoId {
        let id = PhotoId::from(self.next_id());
        self.photos.lock().unwrap().push((id, tenant_id, photo));
        id
    }

    fn replace_with_drafts(&self, group_photo: &GroupPhoto, split: SplitPhoto) {
        let (photos, state) = match split {
            SplitPhoto::Whole(state) => (vec![group_photo.photo_id], state),
            SplitPhoto::Things(things) => {
                self.photos
                    .lock()
                    .unwrap()
                    .retain(|p| p.0 != group_photo.photo_id);
                let stored = things
                    .into_iter()
                    .map(|thing| self.insert_photo(group_photo.tenant_id, thing));
                (stored.collect(), DraftState::Waiting)
            }
        };
        for photo in photos {
            let details = DraftDetails::at_upload(group_photo.location);
            let GroupPhoto {
                tenant_id,
                added_by,
                ..
            } = *group_photo;
            self.insert_draft(tenant_id, added_by, photo, details, state);
        }
    }

    fn group_photo_with_author(&self, group_photo: GroupPhoto) -> Option<GroupPhotoWithAuthor> {
        let users = self.users.lock().unwrap();
        let author = users.iter().find(|u| u.id == group_photo.added_by)?;
        Some(GroupPhotoWithAuthor {
            author: author.email.clone(),
            group_photo,
        })
    }

    fn finish_group_photo(&self, group_photo: &GroupPhoto, outcome: QueueOutcome) {
        let mut group_photos = self.group_photos.lock().unwrap();
        let Some(index) = group_photos.iter().position(|g| g.id == group_photo.id) else {
            return;
        };
        let stored = &mut group_photos[index];
        stored.state = outcome.group_photo_state();
        stored.model_problem = outcome.model_problem(stored.model_problem);
        stored.attempts -= u32::from(!outcome.counts_as_attempt());
        if let Some(delay) = outcome.retry_after() {
            let mut due = self.due.lock().unwrap();
            due.insert(group_photo_key(group_photo.id), Instant::now() + delay);
        }
        match outcome {
            QueueOutcome::GroupPhotoSplit(split) => {
                let split_photo = group_photos.remove(index);
                self.replace_with_drafts(&split_photo, split);
            }
            QueueOutcome::DraftReady(_) | QueueOutcome::TagsSuggested(_) => {
                panic!("a group photo can only end with drafts")
            }
            QueueOutcome::Failed(_) | QueueOutcome::Postponed(_) | QueueOutcome::Interrupted => {}
        }
    }

    fn finish_tag_review(&self, review: &TagReview, outcome: QueueOutcome) {
        let mut reviews = self.tag_reviews.lock().unwrap();
        let Some(index) = reviews.iter().position(|r| r.id == review.id) else {
            return;
        };
        let stored = &mut reviews[index];
        stored.state = outcome.tag_review_state();
        stored.model_problem = outcome.model_problem(stored.model_problem);
        stored.attempts -= u32::from(!outcome.counts_as_attempt());
        if let Some(delay) = outcome.retry_after() {
            let mut due = self.due.lock().unwrap();
            due.insert(tag_review_key(review.id), Instant::now() + delay);
        }
        match outcome {
            QueueOutcome::TagsSuggested(tags) if tags.is_empty() => {
                reviews.remove(index);
            }
            QueueOutcome::TagsSuggested(tags) => stored.tags = tags,
            QueueOutcome::DraftReady(_) | QueueOutcome::GroupPhotoSplit(_) => {
                panic!("a tag review can only end with tags")
            }
            QueueOutcome::Failed(_) | QueueOutcome::Postponed(_) | QueueOutcome::Interrupted => {}
        }
    }

    fn requeue_if_failed(&self, draft: &mut Draft) {
        if draft.state == DraftState::Failed {
            draft.state = DraftState::Waiting;
            draft.attempts = 0;
            draft.model_problem = None;
            let mut due = self.due.lock().unwrap();
            due.insert(draft_key(draft.id), Instant::now());
        }
    }

    fn requeue_group_photo_if_failed(&self, group_photo: &mut GroupPhoto) {
        if group_photo.state == GroupPhotoState::Failed {
            group_photo.state = GroupPhotoState::Waiting;
            group_photo.attempts = 0;
            group_photo.model_problem = None;
            let mut due = self.due.lock().unwrap();
            due.insert(group_photo_key(group_photo.id), Instant::now());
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
type FoundThings = Result<Vec<ThingBox>, DetailSuggestionError>;

/// Stands in for the host's model. Until it has a reply it does not answer.
#[derive(Default)]
pub struct FakeModel {
    reply: Mutex<Option<ModelReply>>,
    replied: Notify,
    asked: Mutex<Vec<SuggestionSource>>,
    found: Mutex<Option<FoundThings>>,
    searched: Mutex<Vec<Photo>>,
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

    /// Answers requests to find things, both those under way and later ones.
    pub fn find(&self, found: FoundThings) {
        *self.found.lock().unwrap() = Some(found);
        self.replied.notify_waiters();
    }

    /// The photos it was asked to find things in so far.
    pub fn searched(&self) -> Vec<Photo> {
        self.searched.lock().unwrap().clone()
    }

    /// The sources received so far.
    pub fn asked(&self) -> Vec<SuggestionSource> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait]
impl DetailSuggestionPort for FakeModel {
    async fn suggest_details(&self, source: &SuggestionSource) -> ModelReply {
        self.asked.lock().unwrap().push(source.clone());
        assert!(!self.panics, "the model adapter broke");
        loop {
            let replied = self.replied.notified();
            if let Some(reply) = self.reply.lock().unwrap().clone() {
                return reply;
            }
            replied.await;
        }
    }

    async fn find_things(&self, photo: &Photo) -> FoundThings {
        self.searched.lock().unwrap().push(photo.clone());
        assert!(!self.panics, "the model adapter broke");
        loop {
            let replied = self.replied.notified();
            if let Some(found) = self.found.lock().unwrap().clone() {
                return found;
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
        Self::over(self.store.clone(), true, &[], model, None)
    }

    /// Also serves the web app from the folder.
    pub fn with_static_ui(root: PathBuf) -> Self {
        Self::over(Arc::default(), true, &[], None, Some(root))
    }

    /// Runs the worker for one draft or group photo. Returns whether there was one to process.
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
        Self::over(Arc::default(), signup_enabled, cors_origins, model, None)
    }

    fn over(
        store: Arc<InMemory>,
        signup_enabled: bool,
        cors_origins: &[&'static str],
        model: Option<Arc<FakeModel>>,
        static_ui: Option<PathBuf>,
    ) -> Self {
        let state = AppState {
            readiness: store.clone(),
            command: store.clone(),
            query: store.clone(),
            user_command: store.clone(),
            user_query: store.clone(),
            user_session_command: store.clone(),
            user_session_query: store.clone(),
            access_token_command: store.clone(),
            access_token_query: store.clone(),
            tenant_command: store.clone(),
            tenant_query: store.clone(),
            authorization: store.clone(),
            tag_command: store.clone(),
            tag_query: store.clone(),
            draft_command: store.clone(),
            draft_query: store.clone(),
            group_photo_command: store.clone(),
            group_photo_query: store.clone(),
            tag_review_command: store.clone(),
            tag_review_query: store.clone(),
            queue: store.clone(),
            photo_query: store.clone(),
            photo_editor: Arc::new(BlockingPhotoEditor),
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
                static_ui,
                cors_origins
                    .iter()
                    .copied()
                    .map(HeaderValue::from_static)
                    .collect(),
            ),
        }
    }

    pub fn sign_in(&self) -> String {
        self.sign_in_as(UserId::from(1))
    }

    pub fn sign_in_as(&self, user: UserId) -> String {
        let (hash, token) = TokenHash::generate();
        let session = UserSession::new(hash, user, 1);
        self.store.sessions.lock().unwrap().push(session);
        token
    }

    /// Creates an access token for the user. `access` is `view` or `view_and_edit`.
    pub async fn connect_assistant(&self, user: UserId, access: &str) -> String {
        let session = self.sign_in_as(user);
        let request = json!({ "name": "Laptop", "access": access });
        let (status, body) = self
            .send(
                Method::POST,
                "/api/me/access-tokens",
                Some(&session),
                request,
            )
            .await;
        assert_eq!(status, StatusCode::CREATED);
        body["data"]["secret"].as_str().unwrap().to_string()
    }

    /// Sends one MCP message and returns the whole JSON-RPC reply.
    pub async fn send_mcp(
        &self,
        credential: Option<&str>,
        method: &str,
        params: Value,
    ) -> (StatusCode, Value) {
        self.send_mcp_with(credential, &[("host", "localhost:3000")], method, params)
            .await
    }

    pub async fn send_mcp_with(
        &self,
        credential: Option<&str>,
        headers: &[(&str, &str)],
        method: &str,
        params: Value,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder()
            .method(Method::POST)
            .uri("/mcp")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json, text/event-stream");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        if let Some(credential) = credential {
            request = request.header(header::AUTHORIZATION, format!("Bearer {credential}"));
        }
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let request = request.body(Body::from(message.to_string())).unwrap();
        let (parts, body) = self.respond(request).await.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        (
            parts.status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Calls an MCP tool and returns its result, which may be a tool error.
    pub async fn call_tool(&self, credential: &str, tool: &str, arguments: Value) -> Value {
        let params = json!({ "name": tool, "arguments": arguments });
        let (status, reply) = self.send_mcp(Some(credential), "tools/call", params).await;
        assert_eq!(status, StatusCode::OK);
        reply["result"].clone()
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
impl AccessTokenCommandPort for InMemory {
    async fn create_access_token(
        &self,
        token: NewAccessToken,
    ) -> Result<AccessToken, AccessTokenCommandError> {
        let created = AccessToken {
            id: AccessTokenId::from(self.next_id()),
            user_id: token.user_id,
            name: token.name,
            access: token.access,
            created: AssetTimestamp::now(),
            revoked: None,
        };
        let mut tokens = self.access_tokens.lock().unwrap();
        tokens.push((token.token_hash, created.clone()));
        Ok(created)
    }

    async fn revoke_access_token(
        &self,
        user_id: UserId,
        id: AccessTokenId,
    ) -> Result<(), AccessTokenCommandError> {
        let mut tokens = self.access_tokens.lock().unwrap();
        let mut tokens = tokens.iter_mut().map(|(_, token)| token);
        let found = tokens.find(|t| t.id == id && t.user_id == user_id && !t.is_revoked());
        let token = found.ok_or(AccessTokenCommandError::NotFound)?;
        token.revoked = Some(AssetTimestamp::now());
        Ok(())
    }
}

#[async_trait]
impl AccessTokenQueryPort for InMemory {
    async fn get_access_token_by_hash(
        &self,
        hash: &TokenHash,
    ) -> Result<Option<AccessToken>, AccessTokenQueryError> {
        let tokens = self.access_tokens.lock().unwrap();
        let found = tokens.iter().find(|(stored, _)| stored == hash);
        Ok(found.map(|(_, token)| token.clone()))
    }

    async fn list_active_access_tokens(
        &self,
        user_id: UserId,
    ) -> Result<Vec<AccessToken>, AccessTokenQueryError> {
        let tokens = self.access_tokens.lock().unwrap();
        let newest_first = tokens.iter().rev().map(|(_, token)| token);
        let active = newest_first.filter(|t| t.user_id == user_id && !t.is_revoked());
        Ok(active.cloned().collect())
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
    async fn create_tenant(
        &self,
        user_id: UserId,
        name: TenantName,
    ) -> Result<Tenant, TenantCommandError> {
        self.check(TenantCommandError::Persist)?;
        let id = self.add_workspace(name.as_str().trim());
        self.set_member(id, user_id, &PermissionSlug::ALL);
        let workspaces = self.workspaces.lock().unwrap();
        let created = workspaces.iter().find(|w| w.tenant.id == id);
        Ok(created.unwrap().tenant.clone())
    }
}

#[async_trait]
impl TenantMembershipQueryPort for InMemory {
    async fn list_tenants_for_user(&self, user_id: UserId) -> Result<Vec<Tenant>, String> {
        self.check(|e| e)?;
        let workspaces = self.workspaces.lock().unwrap();
        let mut tenants: Vec<_> = workspaces
            .iter()
            .filter(|w| w.members.contains_key(&user_id))
            .map(|w| w.tenant.clone())
            .collect();
        tenants.sort_by_key(|t| t.name.as_str().to_lowercase());
        Ok(tenants)
    }
}

#[async_trait]
impl AuthorizationQueryPort for InMemory {
    async fn user_has_permission(
        &self,
        user_id: UserId,
        tenant_id: TenantId,
        permission: PermissionSlug,
    ) -> Result<bool, String> {
        if self.denied.lock().unwrap().contains(&permission) {
            return Ok(false);
        }
        let workspaces = self.workspaces.lock().unwrap();
        if workspaces.is_empty() {
            return Ok(true);
        }
        Ok(workspaces
            .iter()
            .find(|w| w.tenant.id == tenant_id)
            .and_then(|w| w.members.get(&user_id))
            .is_some_and(|held| held.contains(&permission)))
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
        let removed = |tag: &Tag| {
            let mut names = changes.remove_tags.iter();
            names.any(|name| name.normalized() == tag.name.normalized())
        };
        tags.retain(|tag| !removed(tag));
        for name in &changes.add_tags {
            let tag = self.find_or_create_tag(tenant_id, name);
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        tags.sort_by_key(|tag| tag.name.normalized());
        asset.apply_partial(changes);
        if self.database_down_after_edit.swap(false, Ordering::Relaxed) {
            self.take_database_down();
        }
        Ok(())
    }

    async fn set_asset_photo(
        &self,
        tenant_id: TenantId,
        id: AssetId,
        photo: Option<Photo>,
    ) -> Result<(), AssetCommandError> {
        self.check(AssetCommandError::Persist)?;
        let drafts = self.drafts.lock().unwrap();
        let mut assets = self.assets.lock().unwrap();
        let asset = assets
            .iter_mut()
            .map(|a| &mut a.asset)
            .find(|a| a.id == id && a.tenant_id == tenant_id && !a.is_deleted())
            .ok_or(AssetCommandError::NotFound)?;
        let new = photo.map(|photo| self.insert_photo(tenant_id, photo));
        let old = std::mem::replace(&mut asset.photo, new);
        let in_use = drafts.iter().any(|d| Some(d.photo_id) == old)
            || assets.iter().any(|a| a.asset.photo == old);
        if !in_use {
            self.photos.lock().unwrap().retain(|p| Some(p.0) != old);
        }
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
    ) -> Result<DraftWithAuthor, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        if let Some(location) = details.location {
            check_parent(&self.assets.lock().unwrap(), tenant_id, location)?;
        }
        let photo_id = self.insert_photo(tenant_id, photo);
        let draft = self.insert_draft(tenant_id, added_by, photo_id, details, state);
        self.with_author(draft)
            .ok_or_else(|| InboxCommandError::Persist("unknown user".into()))
    }

    async fn edit_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        edits: DraftEdits,
    ) -> Result<DraftRevision, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter_mut()
            .find(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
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
    ) -> Result<AssetWithTags, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let index = drafts
            .iter()
            .position(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
        let mut draft = drafts[index].clone();
        if approval.revision.is_some_and(|seen| seen != draft.revision) {
            return Err(InboxCommandError::ChangedMeanwhile);
        }
        if let Some(location) = approval.location {
            draft.details.location = location;
        }
        let new_asset = draft
            .details
            .into_new_asset()
            .ok_or(InboxCommandError::NameMissing)?;
        let approved = self.insert_asset(tenant_id, new_asset, Some(draft.photo_id))?;
        drafts.remove(index);
        Ok(approved)
    }

    async fn replace_draft_photo(
        &self,
        tenant_id: TenantId,
        id: DraftId,
        seen: &Photo,
        edited: Photo,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter()
            .find(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
        let mut photos = self.photos.lock().unwrap();
        let stored = photos
            .iter_mut()
            .find(|p| p.0 == draft.photo_id && p.2 == *seen)
            .ok_or(InboxCommandError::ChangedMeanwhile)?;
        stored.2 = edited;
        Ok(())
    }

    async fn retry_draft(&self, tenant_id: TenantId, id: DraftId) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let draft = drafts
            .iter_mut()
            .find(|d| d.tenant_id == tenant_id && d.id == id)
            .ok_or(InboxCommandError::NotFound)?;
        self.requeue_if_failed(draft);
        Ok(())
    }

    async fn discard_draft(
        &self,
        tenant_id: TenantId,
        id: DraftId,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        let index = drafts
            .iter()
            .position(|d| d.id == id && d.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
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
impl GroupPhotoCommandPort for InMemory {
    async fn add_group_photo(
        &self,
        tenant_id: TenantId,
        added_by: UserId,
        photo: Photo,
        location: Option<AssetId>,
    ) -> Result<GroupPhotoWithAuthor, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        if let Some(location) = location {
            check_parent(&self.assets.lock().unwrap(), tenant_id, location)?;
        }
        let last_id = self.last_group_photo_id.fetch_add(1, Ordering::Relaxed);
        let group_photo = GroupPhoto {
            id: GroupPhotoId::from(last_id + 1),
            tenant_id,
            photo_id: self.insert_photo(tenant_id, photo),
            added_by,
            location,
            created: AssetTimestamp::now(),
            state: GroupPhotoState::Waiting,
            attempts: 0,
            model_problem: None,
        };
        let mut due = self.due.lock().unwrap();
        due.insert(group_photo_key(group_photo.id), Instant::now());
        self.group_photos.lock().unwrap().push(group_photo.clone());
        self.group_photo_with_author(group_photo)
            .ok_or_else(|| InboxCommandError::Persist("unknown user".into()))
    }

    async fn retry_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut group_photos = self.group_photos.lock().unwrap();
        let group_photo = group_photos
            .iter_mut()
            .find(|g| g.id == id && g.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
        self.requeue_group_photo_if_failed(group_photo);
        Ok(())
    }

    async fn discard_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut group_photos = self.group_photos.lock().unwrap();
        let index = group_photos
            .iter()
            .position(|g| g.id == id && g.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
        let photo_id = group_photos.remove(index).photo_id;
        self.photos.lock().unwrap().retain(|p| p.0 != photo_id);
        Ok(())
    }
}

#[async_trait]
impl GroupPhotoQueryPort for InMemory {
    async fn list_group_photos(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<GroupPhotoWithAuthor>, InboxQueryError> {
        self.check(InboxQueryError::Infrastructure)?;
        let group_photos = self.group_photos.lock().unwrap();
        Ok(group_photos
            .iter()
            .filter(|g| g.tenant_id == tenant_id)
            .filter_map(|g| self.group_photo_with_author(g.clone()))
            .collect())
    }

    async fn get_group_photo(
        &self,
        tenant_id: TenantId,
        id: GroupPhotoId,
    ) -> Result<Option<GroupPhotoWithAuthor>, InboxQueryError> {
        let mut found = self.list_group_photos(tenant_id).await?;
        found.retain(|found| found.group_photo.id == id);
        Ok(found.pop())
    }
}

#[async_trait]
impl QueuePort for InMemory {
    async fn claim_next(&self) -> Result<Option<QueueClaim>, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut claim = self.claim.lock().unwrap();
        if claim.is_some() {
            return Ok(None);
        }
        let mut drafts = self.drafts.lock().unwrap();
        let mut group_photos = self.group_photos.lock().unwrap();
        let mut tag_reviews = self.tag_reviews.lock().unwrap();
        let due = self.due.lock().unwrap();
        let waiting_drafts = drafts
            .iter()
            .filter(|d| d.state == DraftState::Waiting)
            .map(|d| draft_key(d.id));
        let waiting_group_photos = group_photos
            .iter()
            .filter(|g| g.state == GroupPhotoState::Waiting)
            .map(|g| group_photo_key(g.id));
        let waiting_tag_reviews = tag_reviews
            .iter()
            .filter(|r| r.state == TagReviewState::Waiting)
            .map(|r| tag_review_key(r.id));
        let is_tag_review = |key: &EntryKey| key.0 == EntryKind::TagReview.as_str();
        let next = waiting_drafts
            .chain(waiting_group_photos)
            .chain(waiting_tag_reviews)
            .filter(|key| due[key] <= Instant::now())
            .min_by_key(|key| (is_tag_review(key), due[key], *key));
        let Some(next) = next else {
            return Ok(None);
        };
        let entry = if let Some(draft) = drafts.iter_mut().find(|d| draft_key(d.id) == next) {
            draft.attempts += 1;
            draft.state = DraftState::Processing;
            QueueEntry::Draft(draft.clone())
        } else if let Some(review) = tag_reviews
            .iter_mut()
            .find(|r| tag_review_key(r.id) == next)
        {
            review.attempts += 1;
            review.state = TagReviewState::Processing;
            QueueEntry::TagReview(review.clone())
        } else {
            let mut found = group_photos.iter_mut();
            let group_photo = found.find(|g| group_photo_key(g.id) == next).unwrap();
            group_photo.attempts += 1;
            group_photo.state = GroupPhotoState::Processing;
            QueueEntry::GroupPhoto(group_photo.clone())
        };
        let token = self.next_id();
        *claim = Some(StoredClaim {
            entry: next,
            token,
            renewed: Instant::now(),
        });
        Ok(Some(QueueClaim { entry, token }))
    }

    async fn renew_claim(&self, claim: &QueueClaim) -> Result<bool, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut stored = self.claim.lock().unwrap();
        let held = stored.as_mut().filter(|held| held.token == claim.token);
        Ok(held.map(|held| held.renewed = Instant::now()).is_some())
    }

    async fn take_over_claim(
        &self,
        silence: Duration,
    ) -> Result<Option<QueueClaim>, InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut stored = self.claim.lock().unwrap();
        let Some(held) = stored.as_mut().filter(|c| c.renewed.elapsed() >= silence) else {
            return Ok(None);
        };
        let drafts = self.drafts.lock().unwrap();
        let group_photos = self.group_photos.lock().unwrap();
        let draft = drafts.iter().find(|d| draft_key(d.id) == held.entry);
        let group_photo = group_photos
            .iter()
            .find(|g| group_photo_key(g.id) == held.entry);
        let tag_reviews = self.tag_reviews.lock().unwrap();
        let tag_review = tag_reviews
            .iter()
            .find(|r| tag_review_key(r.id) == held.entry);
        let entry = draft
            .cloned()
            .map(QueueEntry::Draft)
            .or_else(|| group_photo.cloned().map(QueueEntry::GroupPhoto))
            .or_else(|| tag_review.cloned().map(QueueEntry::TagReview));
        let Some(entry) = entry else {
            *stored = None;
            return Ok(None);
        };
        held.token = self.next_id();
        held.renewed = Instant::now();
        Ok(Some(QueueClaim {
            entry,
            token: held.token,
        }))
    }

    async fn finish(
        &self,
        claim: &QueueClaim,
        outcome: QueueOutcome,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        if matches!(outcome, QueueOutcome::DraftReady(Some(_)))
            && self.refuse_results.load(Ordering::Relaxed)
        {
            return Err(InboxCommandError::Persist("invalid byte sequence".into()));
        }
        let mut stored = self.claim.lock().unwrap();
        if stored.as_ref().map(|held| held.token) != Some(claim.token) {
            return Ok(());
        }
        *stored = None;
        let draft = match &claim.entry {
            QueueEntry::Draft(draft) => draft,
            QueueEntry::GroupPhoto(group_photo) => {
                self.finish_group_photo(group_photo, outcome);
                return Ok(());
            }
            QueueEntry::TagReview(review) => {
                self.finish_tag_review(review, outcome);
                return Ok(());
            }
        };
        let mut drafts = self.drafts.lock().unwrap();
        if let Some(stored) = drafts.iter_mut().find(|d| d.id == draft.id) {
            stored.state = outcome.draft_state();
            stored.model_problem = outcome.model_problem(stored.model_problem);
            stored.attempts -= u32::from(!outcome.counts_as_attempt());
            if let Some(delay) = outcome.retry_after() {
                let mut due = self.due.lock().unwrap();
                due.insert(draft_key(draft.id), Instant::now() + delay);
            }
            match outcome {
                QueueOutcome::DraftReady(Some(suggested)) => {
                    let before = stored.details.clone();
                    stored.details.fill_unedited(suggested.into());
                    if stored.details != before {
                        stored.revision = stored.revision.next();
                    }
                }
                QueueOutcome::GroupPhotoSplit(_) | QueueOutcome::TagsSuggested(_) => {
                    panic!("a draft can only end with details")
                }
                QueueOutcome::DraftReady(None)
                | QueueOutcome::Failed(_)
                | QueueOutcome::Postponed(_)
                | QueueOutcome::Interrupted => {}
            }
        }
        Ok(())
    }

    async fn retry_failed(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut drafts = self.drafts.lock().unwrap();
        for draft in drafts.iter_mut().filter(|d| d.tenant_id == tenant_id) {
            self.requeue_if_failed(draft);
        }
        let mut group_photos = self.group_photos.lock().unwrap();
        for group_photo in group_photos.iter_mut().filter(|g| g.tenant_id == tenant_id) {
            self.requeue_group_photo_if_failed(group_photo);
        }
        Ok(())
    }
}

#[async_trait]
impl DraftQueryPort for InMemory {
    async fn list_drafts(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<DraftWithAuthor>, InboxQueryError> {
        self.check(InboxQueryError::Infrastructure)?;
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
    ) -> Result<Option<DraftWithAuthor>, InboxQueryError> {
        self.check(InboxQueryError::Infrastructure)?;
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

#[async_trait]
impl TagReviewCommandPort for InMemory {
    async fn start_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut reviews = self.tag_reviews.lock().unwrap();
        for AssetWithTags { asset, .. } in self.active_assets(tenant_id) {
            let index = reviews.iter().position(|r| r.asset_id == asset.id);
            if index.is_some_and(|i| reviews[i].state != TagReviewState::Failed) {
                continue;
            }
            let id = index.map_or_else(|| TagReviewId::from(self.next_id()), |i| reviews[i].id);
            let review = TagReview {
                id,
                tenant_id,
                asset_id: asset.id,
                state: TagReviewState::Waiting,
                attempts: 0,
                model_problem: None,
                tags: Vec::new(),
            };
            let mut due = self.due.lock().unwrap();
            due.insert(tag_review_key(id), Instant::now());
            match index {
                Some(index) => reviews[index] = review,
                None => reviews.push(review),
            }
        }
        Ok(())
    }

    async fn stop_tag_reviews(&self, tenant_id: TenantId) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut reviews = self.tag_reviews.lock().unwrap();
        reviews.retain(|r| r.tenant_id != tenant_id || r.state == TagReviewState::Ready);
        Ok(())
    }

    async fn accept_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
        names: Vec<TagName>,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut reviews = self.tag_reviews.lock().unwrap();
        let index = reviews
            .iter()
            .position(|r| {
                r.id == id && r.tenant_id == tenant_id && r.state == TagReviewState::Ready
            })
            .ok_or(InboxCommandError::NotFound)?;
        let mut assets = self.assets.lock().unwrap();
        let found = assets
            .iter_mut()
            .find(|a| a.asset.id == reviews[index].asset_id && !a.asset.is_deleted())
            .ok_or(InboxCommandError::NotFound)?;
        for name in &names {
            let tag = self.find_or_create_tag(tenant_id, name);
            if !found.tags.contains(&tag) {
                found.tags.push(tag);
            }
        }
        found.tags.sort_by_key(|tag| tag.name.normalized());
        reviews.remove(index);
        Ok(())
    }

    async fn dismiss_tag_review(
        &self,
        tenant_id: TenantId,
        id: TagReviewId,
    ) -> Result<(), InboxCommandError> {
        self.check(InboxCommandError::Persist)?;
        let mut reviews = self.tag_reviews.lock().unwrap();
        let index = reviews
            .iter()
            .position(|r| r.id == id && r.tenant_id == tenant_id)
            .ok_or(InboxCommandError::NotFound)?;
        reviews.remove(index);
        Ok(())
    }
}

#[async_trait]
impl TagReviewQueryPort for InMemory {
    async fn list_tag_reviews(
        &self,
        tenant_id: TenantId,
    ) -> Result<Vec<TagReview>, InboxQueryError> {
        self.check(InboxQueryError::Infrastructure)?;
        let reviews = self.tag_reviews.lock().unwrap();
        let found = reviews.iter().filter(|r| r.tenant_id == tenant_id);
        Ok(found.cloned().collect())
    }
}
