use std::time::Duration;

use axum::http::HeaderValue;
use packrat_infrastructure::ChatApiSettings;

const DEFAULT_MODEL_TIMEOUT: Duration = Duration::from_secs(120);

/// Raw values of the `PACKRAT_MODEL_*` settings.
#[derive(Default)]
pub struct ModelVars {
    pub url: Option<String>,
    pub name: Option<String>,
    pub api_key: Option<String>,
    pub timeout_seconds: Option<String>,
}

/// Reads the model settings. There is no model unless both its URL and name are set.
pub fn parse_model(vars: ModelVars) -> Result<Option<ChatApiSettings>, String> {
    let (base_url, model) = match (non_blank(vars.url), non_blank(vars.name)) {
        (None, None) => return Ok(None),
        (Some(url), Some(name)) => (url, name),
        _ => return Err("PACKRAT_MODEL_URL and PACKRAT_MODEL_NAME must be set together".into()),
    };
    let timeout = match non_blank(vars.timeout_seconds) {
        None => DEFAULT_MODEL_TIMEOUT,
        Some(text) => match text.parse() {
            Ok(seconds) if seconds > 0 => Duration::from_secs(seconds),
            _ => {
                return Err(format!(
                    "PACKRAT_MODEL_TIMEOUT_SECONDS must be a whole number above 0, not {text:?}"
                ));
            }
        },
    };
    Ok(Some(ChatApiSettings {
        base_url,
        model,
        api_key: non_blank(vars.api_key),
        timeout,
    }))
}

fn non_blank(value: Option<String>) -> Option<String> {
    value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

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
