use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use packrat_api::{AppState, build_app};
use packrat_application::*;
use packrat_domain::PermissionSlug;
use packrat_domain::aggregates::partial_asset::PartialAsset;
use packrat_domain::aggregates::user_session::{TokenHash, UserSession};
use packrat_domain::asset::{Asset, AssetId, AssetName, AssetTimestamp};
use packrat_domain::tag::{Tag, TagId, TagName};
use packrat_domain::tenant::{Tenant, TenantId, TenantName};
use packrat_domain::user::{Email, PasswordHash, User, UserId};
use serde_json::Value;
use tower::ServiceExt;

#[derive(Default)]
pub struct InMemory {
    users: Mutex<Vec<User>>,
    sessions: Mutex<Vec<UserSession>>,
    hide_users_from_queries: AtomicBool,
}

impl InMemory {
    /// Makes email lookups miss, as they do when two signups race.
    pub fn hide_users_from_queries(&self) {
        self.hide_users_from_queries.store(true, Ordering::Relaxed);
    }
}

pub struct TestApp {
    pub store: Arc<InMemory>,
    router: Router,
}

impl TestApp {
    pub fn new() -> Self {
        let store = Arc::new(InMemory::default());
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
        };
        Self {
            store,
            router: build_app(state, None),
        }
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let request = Request::post(path)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

#[async_trait]
impl UserCommandPort for InMemory {
    async fn create_user(
        &self,
        email: Email,
        password: PasswordHash,
    ) -> Result<User, UserCommandError> {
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
        let users = self.users.lock().unwrap();
        Ok(users.iter().find(|u| u.id == id).cloned())
    }

    async fn get_user_by_email(&self, email: &Email) -> Result<Option<User>, UserQueryError> {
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
        _: PermissionSlug,
    ) -> Result<bool, String> {
        unimplemented!()
    }
}

#[async_trait]
impl AssetCommandPort for InMemory {
    async fn create_asset(
        &self,
        _: TenantId,
        _: AssetName,
        _: Option<AssetId>,
    ) -> Result<Asset, String> {
        unimplemented!()
    }

    async fn update_asset(&self, _: TenantId, _: AssetId, _: PartialAsset) -> Result<(), String> {
        unimplemented!()
    }

    async fn delete_asset(&self, _: TenantId, _: AssetId) -> Result<(), String> {
        unimplemented!()
    }
}

#[async_trait]
impl AssetQueryPort for InMemory {
    async fn get_asset_by_id(&self, _: TenantId, _: AssetId) -> Option<AssetWithTags> {
        unimplemented!()
    }

    async fn list_active_assets(&self, _: TenantId) -> Vec<AssetWithTags> {
        unimplemented!()
    }

    async fn search_assets(&self, _: TenantId, _: &AssetSearchQuery) -> Vec<AssetWithTags> {
        unimplemented!()
    }

    async fn list_child_assets(&self, _: TenantId, _: AssetId) -> Vec<AssetWithTags> {
        unimplemented!()
    }
}

#[async_trait]
impl TagCommandPort for InMemory {
    async fn ensure_tag(&self, _: TenantId, _: TagName) -> Result<Tag, String> {
        unimplemented!()
    }

    async fn set_asset_tags(&self, _: TenantId, _: AssetId, _: Vec<TagId>) -> Result<(), String> {
        unimplemented!()
    }
}

#[async_trait]
impl TagQueryPort for InMemory {
    async fn list_tags(&self, _: TenantId, _: Option<&str>) -> Vec<Tag> {
        unimplemented!()
    }
}
