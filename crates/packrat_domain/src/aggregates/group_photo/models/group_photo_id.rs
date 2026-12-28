#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
pub struct GroupPhotoId(i64);

impl From<i64> for GroupPhotoId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<GroupPhotoId> for i64 {
    fn from(id: GroupPhotoId) -> Self {
        id.0
    }
}
