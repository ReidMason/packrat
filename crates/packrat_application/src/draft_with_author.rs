use packrat_domain::draft::Draft;
use packrat_domain::user::Email;

/// Read model: a draft and the email of whoever added it.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct DraftWithAuthor {
    pub draft: Draft,
    pub author: Email,
}
