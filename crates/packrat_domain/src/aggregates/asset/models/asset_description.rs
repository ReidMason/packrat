#[derive(Debug, PartialEq, Eq, Clone)]
pub struct AssetDescription(String);

impl AssetDescription {
    /// Trims the text. Blank text is no description.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty()).then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for AssetDescription {
    fn from(s: String) -> Self {
        Self(s)
    }
}

impl From<AssetDescription> for String {
    fn from(description: AssetDescription) -> Self {
        description.0
    }
}
