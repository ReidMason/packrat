#[derive(Debug, PartialEq, Eq, Copy, Clone, Hash)]
pub struct PhotoId(i64);

impl From<i64> for PhotoId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<PhotoId> for i64 {
    fn from(id: PhotoId) -> Self {
        id.0
    }
}
