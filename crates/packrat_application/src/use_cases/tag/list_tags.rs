use packrat_domain::tag::Tag;
use packrat_domain::tenant::TenantId;

use crate::ports::{TagQueryError, TagQueryPort};

pub async fn execute(
    port: &dyn TagQueryPort,
    tenant_id: TenantId,
    prefix: Option<&str>,
) -> Result<Vec<Tag>, TagQueryError> {
    port.list_tags(tenant_id, prefix).await
}
