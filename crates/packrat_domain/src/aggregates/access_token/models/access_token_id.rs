#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub struct AccessTokenId(i64);

impl From<i64> for AccessTokenId {
    fn from(id: i64) -> Self {
        Self(id)
    }
}

impl From<AccessTokenId> for i64 {
    fn from(id: AccessTokenId) -> Self {
        id.0
    }
}
