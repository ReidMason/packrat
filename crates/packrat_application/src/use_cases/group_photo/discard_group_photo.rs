use packrat_domain::group_photo::GroupPhotoId;
use packrat_domain::tenant::TenantId;

use crate::ports::{GroupPhotoCommandPort, InboxCommandError};

pub async fn execute(
    port: &dyn GroupPhotoCommandPort,
    tenant_id: TenantId,
    id: GroupPhotoId,
) -> Result<(), InboxCommandError> {
    port.discard_group_photo(tenant_id, id).await
}
