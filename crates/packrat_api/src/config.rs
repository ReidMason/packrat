use axum::http::HeaderValue;

/// Reads an on/off setting, falling back to `default` when it is unset.
pub fn parse_flag(name: &str, value: Option<&str>, default: bool) -> Result<bool, String> {
    match value.map(str::trim) {
        None | Some("") => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(other) => Err(format!("{name} must be true or false, not {other:?}")),
    }
}

/// Reads a comma-separated list of origins, such as `https://app.example.com`.
pub fn parse_origins(name: &str, value: Option<&str>) -> Result<Vec<HeaderValue>, String> {
    value
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|origin| !origin.is_empty())
        .map(|origin| {
            let host = origin
                .strip_prefix("https://")
                .or_else(|| origin.strip_prefix("http://"))
                .unwrap_or_default();
            if host.is_empty() || host.contains(['/', '*']) {
                return Err(format!(
                    "{name} must list origins like https://app.example.com, not {origin:?}"
                ));
            }
            HeaderValue::from_str(origin).map_err(|e| format!("{name}: {e}"))
        })
        .collect()
}
