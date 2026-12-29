//! Every asset in a workspace, so pages can search it and say where things are without more
//! requests.
use dioxus::prelude::*;

use crate::api_client::{self, AssetDto};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inventory(Vec<AssetDto>);

/// An asset with everything nested inside it.
#[derive(Clone, Debug, PartialEq)]
pub struct Branch {
    pub asset: AssetDto,
    pub held: Vec<Branch>,
}

impl Branch {
    pub fn count(branches: &[Self]) -> usize {
        let held = |branch: &Self| 1 + Self::count(&branch.held);
        branches.iter().map(held).sum()
    }
}

impl Inventory {
    pub fn all(&self) -> &[AssetDto] {
        &self.0
    }

    pub fn get(&self, id: i64) -> Option<&AssetDto> {
        self.0.iter().find(|asset| asset.id == id)
    }

    pub fn location(&self, asset: &AssetDto) -> Option<&AssetDto> {
        self.get(asset.parent_id?)
    }

    /// The containers around an asset, outermost first.
    pub fn trail(&self, asset: &AssetDto) -> Vec<&AssetDto> {
        let mut trail: Vec<&AssetDto> = Vec::new();
        let mut next = self.location(asset);
        while let Some(container) = next.filter(|c| !trail.iter().any(|seen| seen.id == c.id)) {
            trail.push(container);
            next = self.location(container);
        }
        trail.reverse();
        trail
    }

    pub fn held_by(&self, id: i64) -> Vec<&AssetDto> {
        let held = self.0.iter().filter(|asset| asset.parent_id == Some(id));
        held.collect()
    }

    /// Everything nested inside an asset, at any depth.
    pub fn tree(&self, id: i64) -> Vec<Branch> {
        self.branches(id, &mut vec![id])
    }

    fn branches(&self, id: i64, path: &mut Vec<i64>) -> Vec<Branch> {
        let mut branches = Vec::new();
        for asset in self.held_by(id) {
            if path.contains(&asset.id) {
                continue;
            }
            path.push(asset.id);
            branches.push(Branch {
                asset: asset.clone(),
                held: self.branches(asset.id, path),
            });
            path.pop();
        }
        branches
    }

    /// Assets with the text in their name, description or tags, those named so first.
    pub fn matching(&self, text: &str) -> Vec<&AssetDto> {
        let text = text.trim().to_lowercase();
        let has = |field: &str| field.to_lowercase().contains(&text);
        let (mut named, mentioned): (Vec<_>, Vec<_>) = self
            .0
            .iter()
            .filter(|asset| {
                has(&asset.name)
                    || asset.description.as_deref().is_some_and(has)
                    || asset.tags.iter().any(|tag| has(&tag.name))
            })
            .partition(|asset| has(&asset.name));
        named.extend(mentioned);
        named
    }

    pub fn newest(&self, count: usize) -> Vec<&AssetDto> {
        let mut assets: Vec<_> = self.0.iter().collect();
        assets.sort_by_key(|asset| std::cmp::Reverse(asset.id));
        assets.truncate(count);
        assets
    }
}

impl From<Vec<AssetDto>> for Inventory {
    fn from(assets: Vec<AssetDto>) -> Self {
        Self(assets)
    }
}

pub fn use_inventory(tenant_id: ReadSignal<i64>) -> Resource<Result<Inventory, String>> {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    use_resource(move || async move {
        api_client::list_assets(&api_base(), tenant_id(), auth_token().as_deref())
            .await
            .map(Inventory::from)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::TagDto;

    fn asset(id: i64, name: &str, parent_id: Option<i64>) -> AssetDto {
        AssetDto {
            id,
            tenant_id: 1,
            name: name.into(),
            description: None,
            parent_id,
            is_container: false,
            has_photo: false,
            created: String::new(),
            deleted: None,
            tags: vec![],
        }
    }

    fn names(assets: Vec<&AssetDto>) -> Vec<&str> {
        assets.iter().map(|asset| asset.name.as_str()).collect()
    }

    #[test]
    fn the_trail_leads_from_the_outermost_container() {
        let inventory = Inventory(vec![
            asset(1, "Garage", None),
            asset(2, "Toolbox", Some(1)),
            asset(3, "Spanner", Some(2)),
        ]);

        let trail = |id| names(inventory.trail(inventory.get(id).unwrap()));
        assert_eq!(trail(3), ["Garage", "Toolbox"]);
        assert!(trail(1).is_empty());
    }

    #[test]
    fn a_trail_that_loops_still_ends() {
        let inventory = Inventory(vec![asset(1, "A", Some(2)), asset(2, "B", Some(1))]);

        assert_eq!(names(inventory.trail(&inventory.0[0])), ["A", "B"]);
    }

    fn outline(branches: &[Branch]) -> String {
        let outlined = branches.iter().map(|branch| match &branch.held[..] {
            [] => branch.asset.name.clone(),
            held => format!("{} ({})", branch.asset.name, outline(held)),
        });
        outlined.collect::<Vec<_>>().join(", ")
    }

    #[test]
    fn the_tree_holds_everything_nested_inside() {
        let inventory = Inventory(vec![
            asset(1, "Garage", None),
            asset(2, "Toolbox", Some(1)),
            asset(3, "Spanner", Some(2)),
            asset(4, "Bike", Some(1)),
            asset(5, "Kitchen", None),
        ]);

        let tree = inventory.tree(1);
        assert_eq!(outline(&tree), "Toolbox (Spanner), Bike");
        assert_eq!(Branch::count(&tree), 3);
        assert!(inventory.tree(5).is_empty());
    }

    #[test]
    fn a_tree_that_loops_still_ends() {
        let inventory = Inventory(vec![asset(1, "A", Some(2)), asset(2, "B", Some(1))]);

        assert_eq!(outline(&inventory.tree(1)), "B");
    }

    #[test]
    fn search_covers_names_descriptions_and_tags_with_names_first() {
        let tagged = AssetDto {
            tags: vec![TagDto {
                id: 1,
                name: "Tools".into(),
            }],
            ..asset(1, "Hammer", None)
        };
        let described = AssetDto {
            description: Some("Holds every TOOL".into()),
            ..asset(2, "Red box", None)
        };
        let inventory = Inventory(vec![
            tagged,
            described,
            asset(3, "Toolbox", None),
            asset(4, "Tent", None),
        ]);

        assert_eq!(
            names(inventory.matching(" tool ")),
            ["Toolbox", "Hammer", "Red box"]
        );
    }
}
