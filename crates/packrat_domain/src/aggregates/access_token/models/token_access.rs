use crate::PermissionSlug;

/// What a person may grant a token. Deleting assets can't be granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenAccess {
    View,
    ViewAndEdit,
}

impl TokenAccess {
    pub const ALL: [Self; 2] = [Self::View, Self::ViewAndEdit];

    pub const fn permissions(self) -> &'static [PermissionSlug] {
        match self {
            Self::View => &[PermissionSlug::AssetsRead],
            Self::ViewAndEdit => &[PermissionSlug::AssetsRead, PermissionSlug::AssetsWrite],
        }
    }

    pub fn allows(self, permission: PermissionSlug) -> bool {
        self.permissions().contains(&permission)
    }
}
