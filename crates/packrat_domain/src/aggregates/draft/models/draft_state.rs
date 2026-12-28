/// How far the suggested details of a draft have got.
#[derive(Debug, PartialEq, Eq, Copy, Clone)]
pub enum DraftState {
    Waiting,
    Processing,
    Ready,
    Failed,
}

impl DraftState {
    const ALL: [Self; 4] = [Self::Waiting, Self::Processing, Self::Ready, Self::Failed];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Processing => "processing",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == name)
    }
}
