pub mod suggest_details;
pub mod suggest_for_asset;

pub use suggest_details::{SuggestDetailsError, execute as suggest_details};
pub use suggest_for_asset::{
    AssetImprovements, SuggestForAssetError, execute as suggest_for_asset,
};
