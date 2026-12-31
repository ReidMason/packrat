/// How far suggesting tags for an asset has got.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum TagReviewState {
    Waiting,
    Processing,
    Ready,
    Failed,
}

impl TagReviewState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        [Self::Waiting, Self::Processing, Self::Ready, Self::Failed]
            .into_iter()
            .find(|state| state.as_str() == name)
    }
}
