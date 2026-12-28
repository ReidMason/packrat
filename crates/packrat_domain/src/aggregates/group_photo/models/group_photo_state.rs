/// How far splitting a group photo has got. There is no finished state, as drafts then replace it.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum GroupPhotoState {
    Waiting,
    Processing,
    Failed,
}

impl GroupPhotoState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Processing => "processing",
            Self::Failed => "failed",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Waiting, Self::Processing, Self::Failed]
            .into_iter()
            .find(|state| state.as_str() == name)
    }
}
