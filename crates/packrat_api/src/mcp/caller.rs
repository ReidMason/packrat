use axum::http::request::Parts;
use packrat_domain::access_token::AccessToken;
use rmcp::ErrorData;
use rmcp::handler::server::common::{AsRequestContext, FromContextPart};

/// The access token a tool was called with. Take it as a tool method's argument.
pub struct Caller(pub AccessToken);

impl<C: AsRequestContext> FromContextPart<C> for Caller {
    fn from_context_part(context: &mut C) -> Result<Self, ErrorData> {
        let extensions = &context.as_request_context().extensions;
        extensions
            .get::<Parts>()
            .and_then(|request| request.extensions.get::<AccessToken>())
            .cloned()
            .map(Self)
            .ok_or_else(|| ErrorData::internal_error("internal server error", None))
    }
}
