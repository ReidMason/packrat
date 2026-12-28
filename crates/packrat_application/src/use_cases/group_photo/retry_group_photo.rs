use packrat_domain::group_photo::GroupPhotoId;
use packrat_domain::tenant::TenantId;

use crate::ports::{DraftCommandError, GroupPhotoCommandPort};

pub async fn execute(
    port: &dyn GroupPhotoCommandPort,
    tenant_id: TenantId,
    id: GroupPhotoId,
) -> Result<(), DraftCommandError> {
    port.retry_group_photo(tenant_id, id).await
}
