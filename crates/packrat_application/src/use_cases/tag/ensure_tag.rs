use packrat_domain::tag::{Tag, TagName};
use packrat_domain::tenant::TenantId;

use crate::ports::{TagCommandError, TagCommandPort};

pub async fn execute(
    port: &dyn TagCommandPort,
    tenant_id: TenantId,
    name: TagName,
) -> Result<Tag, TagCommandError> {
    port.ensure_tag(tenant_id, name).await
}
