use packrat_domain::group_photo::GroupPhoto;
use packrat_domain::user::Email;

/// Read model: a group photo and the email of whoever added it.
#[derive(Debug, PartialEq, Eq, Clone)]
pub struct GroupPhotoWithAuthor {
    pub group_photo: GroupPhoto,
    pub author: Email,
}
