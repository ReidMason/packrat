use std::sync::Arc;

use packrat_application::{
    AccessTokenCommandPort, AccessTokenQueryPort, AssetCommandPort, AssetQueryPort,
    AuthorizationQueryPort, DetailSuggestionPort, DraftCommandPort, DraftQueryPort,
    GroupPhotoCommandPort, GroupPhotoQueryPort, PasswordHasherPort, PhotoEditorPort,
    PhotoQueryPort, QueuePort, ReadinessPort, TagCommandPort, TagQueryPort, TagReviewCommandPort,
    TagReviewQueryPort, TenantCommandPort, TenantMembershipQueryPort, UserCommandPort,
    UserQueryPort, UserSessionCommandPort, UserSessionQueryPort,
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
    pub access_token_command: Arc<dyn AccessTokenCommandPort>,
    pub access_token_query: Arc<dyn AccessTokenQueryPort>,
    pub tenant_command: Arc<dyn TenantCommandPort>,
    pub tenant_query: Arc<dyn TenantMembershipQueryPort>,
    pub authorization: Arc<dyn AuthorizationQueryPort>,
    pub tag_command: Arc<dyn TagCommandPort>,
    pub tag_query: Arc<dyn TagQueryPort>,
    pub draft_command: Arc<dyn DraftCommandPort>,
    pub draft_query: Arc<dyn DraftQueryPort>,
    pub group_photo_command: Arc<dyn GroupPhotoCommandPort>,
    pub group_photo_query: Arc<dyn GroupPhotoQueryPort>,
    pub tag_review_command: Arc<dyn TagReviewCommandPort>,
    pub tag_review_query: Arc<dyn TagReviewQueryPort>,
    pub queue: Arc<dyn QueuePort>,
    pub photo_query: Arc<dyn PhotoQueryPort>,
    pub photo_editor: Arc<dyn PhotoEditorPort>,
    pub password_hasher: Arc<dyn PasswordHasherPort>,
    /// `None` when the host has not set up a model.
    pub model: Option<Arc<dyn DetailSuggestionPort>>,
    pub signup_enabled: bool,
}
