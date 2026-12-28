use dioxus::prelude::*;

/// One option of a radio `group`, shown as a card.
#[component]
pub fn Choice(
    group: &'static str,
    label: &'static str,
    hint: &'static str,
    checked: bool,
    on_pick: EventHandler<()>,
) -> Element {
    rsx! {
        label {
            class: "flex items-start gap-3 rounded-lg border border-ui-bg-dim p-4 text-sm text-ui-text cursor-pointer hover:bg-ui-bg-dim/50 has-checked:border-ui-primary has-checked:bg-ui-primary/10 focus-within:ring-2 focus-within:ring-ui-secondary has-disabled:opacity-50 has-disabled:cursor-default",
            input {
                r#type: "radio",
                class: "mt-1 accent-ui-primary",
                name: group,
                checked,
                onchange: move |_| on_pick.call(()),
            }
            span {
                class: "flex flex-col",
                span { class: "font-medium", {label} }
                span { class: "text-xs text-ui-text-muted", {hint} }
            }
        }
    }
}
