use dioxus::prelude::*;
use ui::{Icon, Shape, Slider, SliderKind};

use crate::Route;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Dashboard,
    Browse,
    NewAsset,
    Inbox,
    Account,
}

impl Section {
    fn holding(route: &Route) -> Option<Self> {
        match route {
            Route::Home {} => Some(Self::Dashboard),
            Route::AssetBrowse { .. } | Route::AssetDetail { .. } | Route::TagReviews { .. } => {
                Some(Self::Browse)
            }
            Route::NewAsset { .. } => Some(Self::NewAsset),
            Route::Inbox { .. } | Route::DraftDetail { .. } => Some(Self::Inbox),
            Route::Account {} | Route::DebugPage {} => Some(Self::Account),
            Route::Login {} => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Dashboard => "Dashboard",
            Self::Browse => "Browse",
            Self::NewAsset => "New asset",
            Self::Inbox => "Inbox",
            Self::Account => "Account",
        }
    }

    fn shape(self) -> Shape {
        match self {
            Self::Dashboard => Shape::Home,
            Self::Browse => Shape::Shelves,
            Self::NewAsset => Shape::Plus,
            Self::Inbox => Shape::Inbox,
            Self::Account => Shape::Person,
        }
    }
}

fn sections(tenant_id: Option<i64>, can_edit: bool) -> Vec<(Section, Route)> {
    let mut sections = vec![(Section::Dashboard, Route::Home {})];
    if let Some(tenant_id) = tenant_id {
        sections.push((Section::Browse, Route::AssetBrowse { tenant_id }));
        if can_edit {
            sections.push((Section::NewAsset, Route::NewAsset { tenant_id }));
            sections.push((Section::Inbox, Route::Inbox { tenant_id }));
        }
    }
    sections.push((Section::Account, Route::Account {}));
    sections
}

/// A floating sidebar on larger screens and a floating bar along the bottom on small ones.
#[component]
pub fn Nav(tenant_id: Option<i64>, can_edit: bool, inbox_size: usize) -> Element {
    let current = Section::holding(&use_route::<Route>());
    let sections = sections(tenant_id, can_edit);
    let index = sections
        .iter()
        .position(|(section, _)| Some(*section) == current);

    rsx! {
        aside {
            class: "fixed inset-x-3 bottom-[max(0.75rem,env(safe-area-inset-bottom))] z-20 rounded-panel bg-popover p-1.5 shadow-overlay md:sticky md:inset-x-auto md:top-3 md:bottom-auto md:m-3 md:flex md:h-[calc(100dvh-1.5rem)] md:w-60 md:shrink-0 md:flex-col md:gap-4 md:overflow-y-auto md:bg-card md:p-4 md:shadow-lift",
            div {
                class: "hidden items-center gap-3 px-2 py-2 text-lg font-semibold tracking-tight md:flex",
                span {
                    class: "flex size-9 items-center justify-center rounded-control bg-tint text-tint-foreground",
                    Icon { shape: Shape::Box }
                }
                "Packrat"
            }
            nav {
                aria_label: "Main",
                class: "relative grid auto-cols-fr grid-flow-col rounded-[1.375rem] md:auto-cols-auto md:grid-flow-row md:gap-1",
                Slider { kind: SliderKind::Nav, index, count: sections.len() }
                for (section, route) in sections {
                    Link {
                        key: "{section.label()}",
                        class: if Some(section) == current { "{ITEM} text-primary-foreground" } else { "{ITEM} text-muted-foreground hover:bg-accent hover:text-foreground" },
                        to: route,
                        Icon { shape: section.shape() }
                        span { class: "max-w-full truncate", "{section.label()}" }
                        if section == Section::Inbox && inbox_size > 0 {
                            span {
                                class: if Some(section) == current { "{COUNT} bg-primary-foreground text-primary" } else { "{COUNT} bg-primary text-primary-foreground md:bg-tint md:text-tint-foreground" },
                                "{inbox_size}"
                            }
                        }
                    }
                }
            }
        }
    }
}

const ITEM: &str = "relative flex h-13 min-w-0 flex-col items-center justify-center gap-0.5 rounded-full px-1 text-[0.6875rem] font-medium focus-ring md:h-10 md:flex-row md:justify-start md:gap-3 md:px-4 md:text-sm motion-safe:transition-colors motion-safe:duration-stretch-lead motion-safe:ease-flow";

const COUNT: &str = "absolute top-1 left-[calc(50%+0.375rem)] flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[0.625rem] font-semibold tabular-nums md:static md:ml-auto md:h-5 md:min-w-5 md:px-1.5 md:text-xs";

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(tenant_id: Option<i64>, can_edit: bool) -> Vec<&'static str> {
        sections(tenant_id, can_edit)
            .into_iter()
            .map(|(section, _)| section.label())
            .collect()
    }

    #[test]
    fn links_match_what_the_person_can_do() {
        assert_eq!(labels(None, false), ["Dashboard", "Account"]);
        assert_eq!(labels(Some(1), false), ["Dashboard", "Browse", "Account"]);
        assert_eq!(
            labels(Some(1), true),
            ["Dashboard", "Browse", "New asset", "Inbox", "Account"]
        );
    }

    #[test]
    fn pages_opened_from_a_section_stay_in_it() {
        for (path, expected) in [
            ("/tenants/2/assets/7", Some(Section::Browse)),
            ("/tenants/2/assets/tags", Some(Section::Browse)),
            ("/tenants/2/assets/new", Some(Section::NewAsset)),
            ("/tenants/2/inbox/7", Some(Section::Inbox)),
            ("/debug", Some(Section::Account)),
            ("/login", None),
        ] {
            assert_eq!(Section::holding(&path.parse().unwrap()), expected);
        }
    }
}
