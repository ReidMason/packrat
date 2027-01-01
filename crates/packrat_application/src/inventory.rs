use std::collections::HashMap;

use packrat_domain::asset::{AssetId, AssetName};

use crate::asset_with_tags::AssetWithTags;

/// All of a workspace's assets at one moment, for working out where each one is.
pub struct Inventory {
    assets: Vec<AssetWithTags>,
    positions: HashMap<AssetId, usize>,
}

impl Inventory {
    pub fn new(assets: Vec<AssetWithTags>) -> Self {
        let ids = assets.iter().map(|found| found.asset.id);
        let positions = ids.enumerate().map(|(at, id)| (id, at)).collect();
        Self { assets, positions }
    }

    pub fn get(&self, id: AssetId) -> Option<&AssetWithTags> {
        self.positions.get(&id).map(|&at| &self.assets[at])
    }

    /// The assets a container directly holds.
    pub fn contents(&self, id: AssetId) -> impl Iterator<Item = &AssetWithTags> {
        let held = move |found: &&AssetWithTags| found.asset.parent == Some(id);
        self.assets.iter().filter(held)
    }

    /// The names of the containers around an asset, outermost first, then its own.
    pub fn path(&self, id: AssetId) -> Vec<&AssetName> {
        let mut seen = Vec::new();
        let mut names = Vec::new();
        let mut next = self.get(id);
        while let Some(AssetWithTags { asset, .. }) = next.filter(|n| !seen.contains(&n.asset.id)) {
            seen.push(asset.id);
            names.push(&asset.name);
            next = asset.parent.and_then(|location| self.get(location));
        }
        names.reverse();
        names
    }

    /// The path an asset with this name has in a location, or at the top level.
    pub fn path_in<'a>(
        &'a self,
        location: Option<AssetId>,
        name: &'a AssetName,
    ) -> Vec<&'a AssetName> {
        let mut names = location.map(|id| self.path(id)).unwrap_or_default();
        names.push(name);
        names
    }
}
