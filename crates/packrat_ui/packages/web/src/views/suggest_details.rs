use dioxus::core::Task;
use dioxus::prelude::*;

use crate::api_client::{self, SuggestDetailsRequest, SuggestedDetailsDto};

/// Fields a person has changed, which suggestions must leave alone.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Edited {
    pub name: bool,
    pub description: bool,
    pub tags: bool,
    pub is_container: bool,
}

/// Fills the unedited fields of a form from what has been typed. Saves nothing. The caller owns
/// `task`, so it can call [`stop_suggesting`] when the form is saved.
#[component]
pub fn SuggestDetails(
    tenant_id: i64,
    edited: Signal<Edited>,
    name: Signal<String>,
    description: Signal<String>,
    tags: Signal<Vec<String>>,
    tag_text: ReadSignal<String>,
    is_container: Signal<bool>,
    task: Signal<Option<Task>>,
    #[props(default)] disabled: bool,
) -> Element {
    let api_base = use_context::<Signal<String>>();
    let auth_token = use_context::<Signal<Option<String>>>();
    let mut message = use_signal(|| Option::<Result<&'static str, String>>::None);

    let available = use_resource(move || async move {
        api_client::fetch_features(&api_base(), auth_token().as_deref())
            .await
            .is_ok_and(|features| features.suggest_details)
    });
    if available() != Some(true) {
        return rsx! {};
    }

    let suggesting = task().is_some();
    let typed = typed_details(edited(), &name(), &description());

    let mut suggest = move |body: SuggestDetailsRequest| {
        message.set(None);
        let started = spawn(async move {
            let result =
                api_client::suggest_details(&api_base(), tenant_id, &body, auth_token().as_deref())
                    .await;
            message.set(Some(result.map(|suggested| {
                let mut now = *edited.peek();
                now.tags |= !tag_text.peek().trim().is_empty();
                let suggested = unedited(now, suggested);
                let filled = suggested != SuggestedDetailsDto::default();
                if let Some(value) = suggested.name {
                    name.set(value);
                }
                if let Some(value) = suggested.description {
                    description.set(value);
                }
                if !suggested.tags.is_empty() {
                    tags.set(suggested.tags);
                }
                if let Some(value) = suggested.is_container {
                    is_container.set(value);
                }
                if filled {
                    "Suggestions filled in. Check them before saving."
                } else {
                    "Nothing to add to the fields you have not edited."
                }
            })));
            task.set(None);
        });
        task.set(Some(started));
    };

    rsx! {
        div {
            class: "flex flex-wrap items-center gap-3 text-sm",
            button {
                r#type: "button",
                class: "rounded-lg border border-ui-bg-dim px-4 py-2 font-medium text-ui-text hover:bg-ui-bg-dim disabled:opacity-50",
                disabled: disabled || suggesting || typed.is_none(),
                onclick: {
                    let typed = typed.clone();
                    move |_| {
                        if let Some(body) = typed.clone() {
                            suggest(body);
                        }
                    }
                },
                if suggesting { "Suggesting…" } else { "Suggest" }
            }
            div {
                class: "min-w-0 flex-1 text-xs text-ui-text-muted",
                role: "status",
                match message().filter(|_| typed.is_some()) {
                    _ if suggesting => rsx! { "This can take a while. You can keep typing, or save without it." },
                    Some(Err(err)) => rsx! {
                        span { class: "text-ui-error", "{err}" }
                    },
                    Some(Ok(text)) => rsx! { "{text}" },
                    None => rsx! { "Uses the name and description to fill in the rest." },
                }
            }
        }
    }
}

/// Drops a suggestion that is still loading, so it cannot land in the next asset.
pub fn stop_suggesting(mut task: Signal<Option<Task>>) {
    if let Some(task) = task.take() {
        task.cancel();
    }
}

/// Earlier suggestions are left out, so the model is not fed its own guesses.
fn typed_details(edited: Edited, name: &str, description: &str) -> Option<SuggestDetailsRequest> {
    let typed = |edited: bool, text: &str| {
        let text = if edited { text.trim() } else { "" };
        text.to_string()
    };
    let body = SuggestDetailsRequest {
        name: typed(edited.name, name),
        description: typed(edited.description, description),
    };
    (!body.name.is_empty() || !body.description.is_empty()).then_some(body)
}

fn unedited(edited: Edited, suggested: SuggestedDetailsDto) -> SuggestedDetailsDto {
    SuggestedDetailsDto {
        name: suggested.name.filter(|_| !edited.name),
        description: suggested.description.filter(|_| !edited.description),
        tags: if edited.tags {
            Vec::new()
        } else {
            suggested.tags
        },
        is_container: suggested.is_container.filter(|_| !edited.is_container),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggested() -> SuggestedDetailsDto {
        SuggestedDetailsDto {
            name: Some("Toolbox".into()),
            description: Some("Red steel toolbox".into()),
            tags: vec!["Storage".into()],
            is_container: Some(true),
        }
    }

    #[test]
    fn suggestions_leave_edited_fields_alone() {
        assert_eq!(unedited(Edited::default(), suggested()), suggested());

        let name_and_container = Edited {
            name: true,
            is_container: true,
            ..Edited::default()
        };
        assert_eq!(
            unedited(name_and_container, suggested()),
            SuggestedDetailsDto {
                name: None,
                is_container: None,
                ..suggested()
            }
        );

        let all = Edited {
            name: true,
            description: true,
            tags: true,
            is_container: true,
        };
        assert_eq!(unedited(all, suggested()), SuggestedDetailsDto::default());
    }

    #[test]
    fn only_typed_text_is_sent() {
        let name = Edited {
            name: true,
            ..Edited::default()
        };

        assert_eq!(
            typed_details(name, " tool box ", "Suggested earlier"),
            Some(SuggestDetailsRequest {
                name: "tool box".into(),
                description: String::new(),
            })
        );
        assert_eq!(typed_details(name, " ", "Suggested earlier"), None);
        assert_eq!(typed_details(Edited::default(), "Toolbox", ""), None);
    }
}
