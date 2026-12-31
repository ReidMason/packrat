use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use packrat_application::{
    InboxCommandError, accept_tag_review, dismiss_tag_review, list_tag_reviews, start_tag_reviews,
    stop_tag_reviews,
};
use packrat_domain::tag::TagName;
use packrat_domain::tag_review::TagReviewId;
use packrat_domain::tenant::TenantId;

use super::drafts::{command_error, ensure_can_edit};
use super::suggestions::configured_model;
use crate::dto::{AcceptTagReviewDto, SuccessBody, TagReviewsDto};
use crate::error::{ApiError, api_error, internal_error};
use crate::middleware::AuthSession;
use crate::state::AppState;

fn tag_review_error(err: InboxCommandError) -> ApiError {
    match err {
        InboxCommandError::NotFound => api_error(
            StatusCode::NOT_FOUND,
            "these suggested tags are gone; someone may have already handled them",
        ),
        err => command_error(err),
    }
}

pub async fn list_tag_reviews_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<Json<SuccessBody<TagReviewsDto>>, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let reviews = list_tag_reviews(
        state.tag_review_query.as_ref(),
        state.query.as_ref(),
        state.tag_query.as_ref(),
        TenantId::from(tenant_id),
    )
    .await
    .map_err(internal_error)?;
    Ok(Json(SuccessBody::new(reviews.into())))
}

pub async fn start_tag_reviews_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    configured_model(&state)?;
    start_tag_reviews(
        state.tag_review_command.as_ref(),
        state.tag_review_query.as_ref(),
        state.query.as_ref(),
        TenantId::from(tenant_id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(internal_error)
}

pub async fn stop_tag_reviews_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path(tenant_id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    stop_tag_reviews(state.tag_review_command.as_ref(), TenantId::from(tenant_id))
        .await
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(tag_review_error)
}

pub async fn accept_tag_review_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
    Json(body): Json<AcceptTagReviewDto>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    let tags: Vec<TagName> = body
        .tags
        .iter()
        .map(|name| TagName::parse(name))
        .collect::<Result<_, _>>()
        .map_err(|message| api_error(StatusCode::BAD_REQUEST, message))?;
    if tags.is_empty() {
        return Err(api_error(
            StatusCode::BAD_REQUEST,
            "choose at least one tag to accept",
        ));
    }
    accept_tag_review(
        state.tag_review_command.as_ref(),
        TenantId::from(tenant_id),
        TagReviewId::from(id),
        tags,
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(tag_review_error)
}

pub async fn dismiss_tag_review_handler(
    State(state): State<AppState>,
    Extension(session): Extension<AuthSession>,
    Path((tenant_id, id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    ensure_can_edit(&state, &session, tenant_id).await?;
    dismiss_tag_review(
        state.tag_review_command.as_ref(),
        TenantId::from(tenant_id),
        TagReviewId::from(id),
    )
    .await
    .map(|_| StatusCode::NO_CONTENT)
    .map_err(tag_review_error)
}
