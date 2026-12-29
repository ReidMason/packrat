use dioxus::prelude::*;
use ui::{Icon, List, ListItem, Shape};

use super::asset_row::{AssetRow, Row};
use crate::inventory::Branch;

/// Assets as rows that open them, with everything nested inside each one below it.
#[component]
pub fn AssetTree(branches: Vec<Branch>) -> Element {
    rsx! {
        List { Branches { branches } }
    }
}

#[component]
fn Branches(branches: Vec<Branch>, #[props(default)] nested: bool) -> Element {
    let indent = nested || branches.iter().any(|branch| !branch.held.is_empty());
    rsx! {
        for branch in branches {
            ListItem {
                key: "{branch.asset.id}",
                BranchRow { branch, indent }
            }
        }
    }
}

#[component]
fn BranchRow(branch: Branch, indent: bool) -> Element {
    let mut open = use_signal(|| true);
    let Branch { asset, held } = branch;
    let turn = if open() { "rotate-90" } else { "" };

    rsx! {
        div {
            class: "flex items-stretch",
            if !held.is_empty() {
                button {
                    r#type: "button",
                    class: "flex w-10 shrink-0 items-center justify-center text-muted-foreground focus-ring focus-visible:-outline-offset-2 hover:bg-accent/60 active:bg-accent",
                    aria_label: "Inside {asset.name}",
                    aria_expanded: open(),
                    onclick: move |_| open.toggle(),
                    Icon {
                        shape: Shape::ChevronRight,
                        class: "size-4 motion-safe:transition-transform motion-safe:duration-press motion-safe:ease-flow {turn}",
                    }
                }
            } else if indent {
                span { class: "w-10 shrink-0" }
            }
            div {
                class: "min-w-0 flex-1",
                Row { row: AssetRow::held(asset) }
            }
        }
        if open() && !held.is_empty() {
            ul {
                class: "ml-5 divide-y divide-border border-t border-border",
                Branches { branches: held, nested: true }
            }
        }
    }
}
