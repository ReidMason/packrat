pub mod create_asset;
pub mod delete_asset;
pub mod get_asset;
pub mod get_asset_photo;
pub mod list_assets;
pub mod list_child_assets;
pub mod search_assets;
pub mod suggest_locations;
pub mod update_asset;

pub use create_asset::execute as create_asset;
pub use delete_asset::execute as delete_asset;
pub use get_asset::execute as get_asset;
pub use get_asset_photo::{GetAssetPhotoError, execute as get_asset_photo};
pub use list_assets::execute as list_assets;
pub use list_child_assets::execute as list_child_assets;
pub use search_assets::execute as search_assets;
pub use suggest_locations::execute as suggest_locations;
pub use update_asset::execute as update_asset;
