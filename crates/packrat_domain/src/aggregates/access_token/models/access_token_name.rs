#[derive(Debug, PartialEq, Eq, Clone)]
pub struct AccessTokenName(String);

impl AccessTokenName {
    /// Trims the text. Blank text is no name.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        (!text.is_empty()).then(|| Self(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
