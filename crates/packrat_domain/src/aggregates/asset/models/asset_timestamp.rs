use jiff::Timestamp;

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Copy, Clone)]
pub struct AssetTimestamp(Timestamp);

impl AssetTimestamp {
    pub fn now() -> Self {
        Self(Timestamp::now())
    }

    pub fn static_for_tests() -> Self {
        Self(Timestamp::constant(1735689600, 0))
    }
}

impl std::fmt::Display for AssetTimestamp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl From<Timestamp> for AssetTimestamp {
    fn from(timestamp: Timestamp) -> Self {
        Self(timestamp)
    }
}

impl From<AssetTimestamp> for Timestamp {
    fn from(timestamp: AssetTimestamp) -> Self {
        timestamp.0
    }
}
