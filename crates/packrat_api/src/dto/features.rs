use serde::Serialize;

/// Optional features this server has turned on.
#[derive(Serialize)]
pub struct FeaturesDto {
    pub suggest_details: bool,
}
