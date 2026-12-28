pub mod add_draft;
pub mod approve_draft;
pub mod discard_draft;
pub mod edit_draft;
pub mod get_draft;
pub mod get_draft_photo;
pub mod list_drafts;
pub mod locate_drafts;
pub mod suggest_for_draft;

pub use add_draft::execute as add_draft;
pub use approve_draft::execute as approve_draft;
pub use discard_draft::execute as discard_draft;
pub use edit_draft::execute as edit_draft;
pub use get_draft::execute as get_draft;
pub use get_draft_photo::{GetDraftPhotoError, execute as get_draft_photo};
pub use list_drafts::execute as list_drafts;
pub use locate_drafts::{DraftLocation, LocateDraftsError, execute as locate_drafts};
pub use suggest_for_draft::{SuggestForDraftError, execute as suggest_for_draft};
