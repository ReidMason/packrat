use axum::http::request::Parts;
use packrat_domain::access_token::AccessToken;
use rmcp::handler::server::common::{AsRequestContext, FromContextPart};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer};

/// The access token a tool was called with. Take it as a tool method's argument.
pub struct Caller(pub AccessToken);

impl Caller {
    pub fn of(context: &RequestContext<RoleServer>) -> Result<Self, ErrorData> {
        context
            .extensions
            .get::<Parts>()
            .and_then(|request| request.extensions.get::<AccessToken>())
            .cloned()
            .map(Self)
            .ok_or_else(|| ErrorData::internal_error("internal server error", None))
    }
}

impl<C: AsRequestContext> FromContextPart<C> for Caller {
    fn from_context_part(context: &mut C) -> Result<Self, ErrorData> {
        Self::of(context.as_request_context())
    }
}
