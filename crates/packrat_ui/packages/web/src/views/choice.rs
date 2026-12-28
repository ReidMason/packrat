use dioxus::prelude::*;

/// One option of a radio `group`, shown as a tile.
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
            class: "flex cursor-pointer items-start gap-3 rounded-well border border-input bg-field p-4 text-sm hover:bg-accent has-checked:border-primary has-checked:bg-accent has-checked:inset-ring has-checked:inset-ring-primary has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-primary has-disabled:cursor-not-allowed has-disabled:opacity-60 motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow",
            input {
                r#type: "radio",
                class: "mt-0.5 size-4 shrink-0 accent-primary outline-none",
                name: group,
                checked,
                onchange: move |_| on_pick.call(()),
            }
            span {
                class: "grid gap-0.5",
                span { class: "font-medium", {label} }
                span { class: "text-muted-foreground", {hint} }
            }
        }
    }
}
