use std::sync::Arc;

use packrat_application::{
    AssetCommandPort, AssetQueryPort, AuthorizationQueryPort, DetailSuggestionPort,
    DraftCommandPort, DraftQueryPort, DraftQueuePort, PasswordHasherPort, PhotoQueryPort,
    ReadinessPort, TagCommandPort, TagQueryPort, TenantCommandPort, TenantMembershipQueryPort,
    UserCommandPort, UserQueryPort, UserSessionCommandPort, UserSessionQueryPort,
};

#[derive(Clone)]
pub struct AppState {
    pub readiness: Arc<dyn ReadinessPort>,
    pub command: Arc<dyn AssetCommandPort>,
    pub query: Arc<dyn AssetQueryPort>,
    pub user_command: Arc<dyn UserCommandPort>,
    pub user_query: Arc<dyn UserQueryPort>,
    pub user_session_command: Arc<dyn UserSessionCommandPort>,
    pub user_session_query: Arc<dyn UserSessionQueryPort>,
    pub tenant_command: Arc<dyn TenantCommandPort>,
    pub tenant_query: Arc<dyn TenantMembershipQueryPort>,
    pub authorization: Arc<dyn AuthorizationQueryPort>,
    pub tag_command: Arc<dyn TagCommandPort>,
    pub tag_query: Arc<dyn TagQueryPort>,
    pub draft_command: Arc<dyn DraftCommandPort>,
    pub draft_query: Arc<dyn DraftQueryPort>,
    pub draft_queue: Arc<dyn DraftQueuePort>,
    pub photo_query: Arc<dyn PhotoQueryPort>,
    pub password_hasher: Arc<dyn PasswordHasherPort>,
    /// `None` when the host has not set up a model.
    pub model: Option<Arc<dyn DetailSuggestionPort>>,
    pub signup_enabled: bool,
}
