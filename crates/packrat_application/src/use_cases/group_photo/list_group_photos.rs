use packrat_domain::tenant::TenantId;

use crate::GroupPhotoWithAuthor;
use crate::ports::{GroupPhotoQueryPort, InboxQueryError};

pub async fn execute(
    port: &dyn GroupPhotoQueryPort,
    tenant_id: TenantId,
) -> Result<Vec<GroupPhotoWithAuthor>, InboxQueryError> {
    port.list_group_photos(tenant_id).await
}
