use std::collections::{BTreeMap, BTreeSet};

use dioxus::prelude::*;
use ui::{
    Alert, Button, ButtonSize, ButtonVariant, EmptyState, List, ListItem, Page, PageHeader, Shape,
    Spinner, Tone,
};

use super::asset_row::{AssetListSkeleton, Thumbnail};
use super::tag_picker::NewBadge;
use crate::api_client::{self, DraftError, ModelProblem, TagReviewDto, TagReviewsDto};
use crate::permissions::CanEditAssets;
use crate::polling::{use_polled, Pace};
use crate::Route;

/// Which suggested tags to add, by review and name.
#[derive(Clone, Default, PartialEq)]
struct Choices(BTreeMap<(i64, String), bool>);

impl Choices {
    /// Picks the tags seen for the first time that the workspace already has. Later news about a tag
    /// never changes what a person sees picked.
    fn include(&mut self, reviews: &[TagReviewDto]) {
        for review in reviews {
            for tag in &review.tags {
                let key = (review.id, tag.name.clone());
                self.0.entry(key).or_insert(!tag.is_new);
            }
        }
    }

    fn set(&mut self, review: i64, tag: &str, picked: bool) {
        self.0.insert((review, tag.to_string()), picked);
    }

    fn has(&self, review: i64, tag: &str) -> bool {
        let picked = self.0.get(&(review, tag.to_string()));
        picked.copied().unwrap_or(false)
    }

    fn picked(&self, review: &TagReviewDto) -> Vec<String> {
        let names = review.tags.iter().map(|tag| &tag.name);
        names
            .filter(|name| self.has(review.id, name))
            .cloned()
            .collect()
    }
}

fn pace(reviews: &TagReviewsDto) -> Option<Pace> {
    if reviews.waiting == 0 {
        return None;
    }
    let only_later = reviews.model_problem.is_some() || reviews.waiting == reviews.retrying;
    Some(if only_later { Pace::Slow } else { Pace::Fast })
}

fn count_assets(count: usize) -> String {
    match count {
        1 => "1 asset".into(),
        _ => format!("{count} assets"),
    }
}

/// Has the model suggest tags for every asset, and shows them for a person to accept or dismiss.
#[component]
pub fn TagReviews(tenant_id: ReadSignal<i64>) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let CanEditAssets(can_edit) = use_context();

    let mut choices = use_signal(Choices::default);
    let mut handled = use_signal(BTreeSet::<i64>::new);
    let mut errors = use_signal(BTreeMap::<i64, String>::new);
    let mut busy = use_signal(|| false);
    let mut accepting_all = use_signal(|| false);
    let mut started = use_signal(|| false);
    let mut run_error = use_signal(|| Option::<String>::None);

    let load = move || async move {
        let found = api_client::list_tag_reviews(&api_base(), tenant_id(), auth_token().as_deref())
            .await
            .map_err(DraftError::Other)?;
        choices.write().include(&found.ready);
        Ok(found)
    };
    let polled = use_polled(load, pace);
    let reviews = use_memo(move || {
        let mut loaded = polled.loaded.read().clone()?;
        if let Ok(reviews) = &mut loaded {
            let handled = handled.read();
            reviews.ready.retain(|review| !handled.contains(&review.id));
        }
        Some(loaded)
    });

    let start = move |_| {
        busy.set(true);
        run_error.set(None);
        spawn(async move {
            let (base, token) = (api_base(), auth_token());
            match api_client::start_tag_reviews(&base, tenant_id(), token.as_deref()).await {
                Ok(()) => started.set(true),
                Err(message) => run_error.set(Some(message)),
            }
            busy.set(false);
            polled.restart();
        });
    };
    let stop = move |_| {
        busy.set(true);
        run_error.set(None);
        spawn(async move {
            let (base, token) = (api_base(), auth_token());
            let stopped = api_client::stop_tag_reviews(&base, tenant_id(), token.as_deref()).await;
            run_error.set(stopped.err());
            busy.set(false);
            polled.restart();
        });
    };

    let accept = move |accepted: Vec<(i64, Vec<String>)>| async move {
        busy.set(true);
        let (base, token) = (api_base(), auth_token());
        for (id, tags) in accepted {
            errors.write().remove(&id);
            let saved =
                api_client::accept_tag_review(&base, tenant_id(), id, &tags, token.as_deref());
            match saved.await {
                Ok(()) => {
                    handled.write().insert(id);
                }
                Err(message) => {
                    errors.write().insert(id, message);
                }
            }
        }
        busy.set(false);
        polled.restart();
    };
    let accept_all = move |_| async move {
        let accepted = match &*reviews.read() {
            Some(Ok(reviews)) => all_picked(&reviews.ready, &choices.read()),
            _ => return,
        };
        accepting_all.set(true);
        accept(accepted).await;
        accepting_all.set(false);
    };
    let dismiss = move |id: i64| async move {
        busy.set(true);
        errors.write().remove(&id);
        let (base, token) = (api_base(), auth_token());
        match api_client::dismiss_tag_review(&base, tenant_id(), id, token.as_deref()).await {
            Ok(()) => {
                handled.write().insert(id);
            }
            Err(message) => {
                errors.write().insert(id, message);
            }
        }
        busy.set(false);
        polled.restart();
    };

    let running = matches!(&*reviews.read(), Some(Ok(reviews)) if reviews.waiting > 0);
    let idle = matches!(
        &*reviews.read(),
        Some(Ok(reviews)) if reviews.waiting == 0 && (reviews.failed > 0 || !reviews.ready.is_empty())
    );

    rsx! {
        Page {
            PageHeader {
                title: "Suggested tags",
                actions: rsx! {
                    if can_edit() && running {
                        Button {
                            variant: ButtonVariant::Outline,
                            disabled: busy(),
                            onclick: stop,
                            "Stop"
                        }
                    } else if can_edit() && idle {
                        Button {
                            variant: ButtonVariant::Outline,
                            disabled: busy(),
                            onclick: start,
                            "Check every asset"
                        }
                    }
                },
            }
            if let Some(message) = run_error() {
                Alert { title: "That didn't work", "{message}" }
            }
            match &*reviews.read() {
                None => rsx! { AssetListSkeleton {} },
                Some(Err(DraftError::AlreadyHandled(e) | DraftError::Other(e))) => rsx! {
                    Alert { title: "Could not load the suggested tags", "{e}" }
                },
                Some(Ok(found)) => rsx! {
                    Progress { reviews: found.clone() }
                    if !found.ready.is_empty() {
                        section {
                            class: "space-y-3",
                            div {
                                class: "flex min-h-10 flex-wrap items-center justify-between gap-x-4 gap-y-2",
                                h2 { class: "text-base font-semibold tracking-[-0.015em]",
                                    "{count_assets(found.ready.len())} to review"
                                }
                                if can_edit() {
                                    Button {
                                        loading: accepting_all(),
                                        disabled: busy() || all_picked(&found.ready, &choices.read()).is_empty(),
                                        onclick: accept_all,
                                        "Accept all selected"
                                    }
                                }
                            }
                            List {
                                for review in found.ready.iter().cloned() {
                                    ListItem {
                                        key: "{review.id}",
                                        ReviewRow {
                                            error: errors.read().get(&review.id).cloned(),
                                            choices,
                                            disabled: busy() || !can_edit(),
                                            on_accept: move |accepted| accept(vec![accepted]),
                                            on_dismiss: dismiss,
                                            review,
                                        }
                                    }
                                }
                            }
                        }
                    } else if found.waiting == 0 && found.failed == 0 {
                        EmptyState {
                            shape: Shape::Box,
                            title: if started() { "No more tags to review" } else { "Suggest tags for every asset" },
                            description: "The model looks at each asset in the background. Assets only get the tags you accept.",
                            action: rsx! {
                                if can_edit() {
                                    Button { loading: busy(), onclick: start,
                                        if started() { "Check again" } else { "Suggest tags" }
                                    }
                                }
                            },
                        }
                    }
                },
            }
        }
    }
}

fn all_picked(reviews: &[TagReviewDto], choices: &Choices) -> Vec<(i64, Vec<String>)> {
    let picked = reviews.iter().map(|r| (r.id, choices.picked(r)));
    picked.filter(|(_, tags)| !tags.is_empty()).collect()
}

#[component]
fn Progress(reviews: TagReviewsDto) -> Element {
    rsx! {
        match reviews.model_problem {
            Some(ModelProblem::Unreachable) => rsx! {
                Alert {
                    tone: Tone::Warning,
                    title: "The model is offline",
                    "The remaining assets will be checked once it's back."
                }
            },
            Some(ModelProblem::Refused) => rsx! {
                Alert {
                    title: "The model isn't working",
                    "Ask whoever hosts Packrat to check its model settings."
                }
            },
            None => rsx! {},
        }
        if reviews.failed > 0 {
            Alert {
                tone: Tone::Warning,
                title: "{count_assets(reviews.failed)} could not be checked",
                "Check every asset again to retry."
            }
        }
        if reviews.waiting > 0 {
            div {
                role: "status",
                class: "flex items-center gap-3 rounded-well bg-well p-4 text-sm",
                if reviews.model_problem.is_none() {
                    Spinner { class: "size-5 text-primary" }
                }
                "{count_assets(reviews.waiting)} left to check. You can leave this page."
            }
        }
    }
}

#[component]
fn ReviewRow(
    review: TagReviewDto,
    choices: Signal<Choices>,
    error: Option<String>,
    disabled: bool,
    on_accept: EventHandler<(i64, Vec<String>)>,
    on_dismiss: EventHandler<i64>,
) -> Element {
    let id = review.id;
    let picked = choices.read().picked(&review);
    let nothing_picked = picked.is_empty();
    let asset = review.asset;
    let current: Vec<&str> = asset.tags.iter().map(|tag| tag.name.as_str()).collect();
    let current = current.join(", ");

    rsx! {
        div {
            class: "flex flex-col gap-3 px-4 py-3 sm:flex-row sm:items-center sm:gap-6",
            div {
                class: "flex min-w-0 flex-1 items-start gap-3",
                Thumbnail { asset: asset.clone() }
                div {
                    class: "grid min-w-0 flex-1 gap-2",
                    div {
                        class: "grid gap-0.5",
                        Link {
                            class: "w-fit max-w-full truncate rounded-sm font-medium underline-offset-4 focus-ring hover:underline",
                            to: Route::AssetDetail { tenant_id: asset.tenant_id, id: asset.id },
                            "{asset.name}"
                        }
                        if !current.is_empty() {
                            p { class: "truncate text-muted-foreground", "Has {current}" }
                        }
                    }
                    ul {
                        aria_label: "Suggested tags for {asset.name}",
                        class: "flex flex-wrap gap-2",
                        for tag in review.tags {
                            li {
                                key: "{tag.name}",
                                class: "max-w-full",
                                label {
                                    class: "flex min-h-8 max-w-full cursor-pointer items-center gap-2 rounded-full bg-well px-3 py-1",
                                    input {
                                        r#type: "checkbox",
                                        class: "size-4 shrink-0 accent-primary focus-ring",
                                        checked: choices.read().has(id, &tag.name),
                                        disabled,
                                        onchange: {
                                            let name = tag.name.clone();
                                            move |e: FormEvent| choices.write().set(id, &name, e.checked())
                                        },
                                    }
                                    span { class: "truncate", "{tag.name}" }
                                    if tag.is_new {
                                        NewBadge {}
                                    }
                                }
                            }
                        }
                    }
                    if let Some(message) = error {
                        p { role: "alert", class: "font-medium text-destructive", "{message}" }
                    }
                }
            }
            div {
                class: "flex shrink-0 justify-end gap-1",
                Button {
                    variant: ButtonVariant::Ghost,
                    size: ButtonSize::Small,
                    disabled,
                    onclick: move |_| on_dismiss.call(id),
                    "Dismiss"
                    span { class: "sr-only", " tags for {asset.name}" }
                }
                Button {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Small,
                    disabled: disabled || nothing_picked,
                    onclick: move |_| on_accept.call((id, picked.clone())),
                    "Accept"
                    span { class: "sr-only", " tags for {asset.name}" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api_client::{AssetDto, ReviewedTagDto};

    fn review(id: i64, tags: &[(&str, bool)]) -> TagReviewDto {
        let tags = tags.iter().map(|(name, is_new)| ReviewedTagDto {
            name: name.to_string(),
            is_new: *is_new,
        });
        TagReviewDto {
            id,
            asset: AssetDto {
                id,
                tenant_id: 1,
                name: "Drill".into(),
                description: None,
                parent_id: None,
                is_container: false,
                has_photo: false,
                created: String::new(),
                deleted: None,
                tags: vec![],
            },
            tags: tags.collect(),
        }
    }

    #[test]
    fn tags_new_to_the_workspace_have_to_be_picked_by_hand() {
        let reviews = [
            review(1, &[("Tool", false), ("Electric", true)]),
            review(2, &[("Electric", true)]),
        ];
        let mut choices = Choices::default();
        choices.include(&reviews);
        assert_eq!(all_picked(&reviews, &choices), [(1, vec!["Tool".into()])]);

        choices.set(2, "Electric", true);
        assert_eq!(all_picked(&reviews, &choices).len(), 2);
    }

    #[test]
    fn reloading_never_changes_what_is_picked() {
        let mut choices = Choices::default();
        choices.include(&[review(1, &[("Tool", false), ("Electric", true)])]);
        choices.set(1, "Tool", false);

        let no_longer_new = review(1, &[("Tool", false), ("Electric", false)]);
        choices.include(std::slice::from_ref(&no_longer_new));

        assert!(choices.picked(&no_longer_new).is_empty());
    }

    #[test]
    fn reloads_slow_down_when_nothing_will_happen_soon() {
        let reviews = |waiting, retrying, model_problem| TagReviewsDto {
            waiting,
            retrying,
            model_problem,
            ..Default::default()
        };
        assert_eq!(pace(&reviews(0, 0, None)), None);
        assert_eq!(pace(&reviews(2, 1, None)), Some(Pace::Fast));
        assert_eq!(pace(&reviews(1, 1, None)), Some(Pace::Slow));
        let offline = Some(ModelProblem::Unreachable);
        assert_eq!(pace(&reviews(2, 0, offline)), Some(Pace::Slow));
    }
}
