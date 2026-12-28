use axum::Json;
use axum::extract::State;

use crate::dto::{FeaturesDto, SuccessBody};
use crate::state::AppState;

pub async fn features_handler(State(state): State<AppState>) -> Json<SuccessBody<FeaturesDto>> {
    Json(SuccessBody::new(FeaturesDto {
        suggest_details: state.model.is_some(),
    }))
}
