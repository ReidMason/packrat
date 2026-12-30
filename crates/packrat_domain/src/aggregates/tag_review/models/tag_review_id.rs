#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
pub struct TagReviewId(i64);

impl From<i64> for TagReviewId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<TagReviewId> for i64 {
    fn from(id: TagReviewId) -> Self {
        id.0
    }
}
