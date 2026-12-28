#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
pub struct DraftId(i64);

impl From<i64> for DraftId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<DraftId> for i64 {
    fn from(id: DraftId) -> Self {
        id.0
    }
}
