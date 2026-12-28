/// Goes up with every change to a draft's details, so an approval can name the details it is for.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub struct DraftRevision(i64);

impl DraftRevision {
    pub const FIRST: Self = Self(1);

    pub fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

impl From<i64> for DraftRevision {
    fn from(revision: i64) -> Self {
        Self(revision)
    }
}

impl From<DraftRevision> for i64 {
    fn from(revision: DraftRevision) -> Self {
        revision.0
    }
}
