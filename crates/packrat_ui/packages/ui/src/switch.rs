use dioxus::prelude::*;

/// A setting that takes effect as soon as it is changed.
#[component]
pub fn Switch(
    label: String,
    checked: bool,
    #[props(default)] disabled: bool,
    onchange: EventHandler<bool>,
) -> Element {
    let track = if checked {
        "border-primary bg-primary"
    } else {
        "border-input bg-field"
    };
    let thumb = if checked {
        "left-[1.375rem] right-[0.1875rem] bg-primary-foreground motion-safe:[transition-duration:var(--transition-duration-stretch-trail),var(--transition-duration-stretch-lead),var(--transition-duration-press)]"
    } else {
        "left-[0.1875rem] right-[1.375rem] bg-muted-foreground motion-safe:[transition-duration:var(--transition-duration-stretch-lead),var(--transition-duration-stretch-trail),var(--transition-duration-press)]"
    };
    rsx! {
        label {
            class: "flex min-h-10 items-center justify-between gap-4 text-sm font-medium",
            "{label}"
            button {
                r#type: "button",
                role: "switch",
                aria_checked: checked,
                disabled,
                class: "relative h-6.5 w-11 shrink-0 rounded-full border focus-ring disabled:cursor-not-allowed disabled:opacity-60 motion-safe:transition-colors motion-safe:duration-press motion-safe:ease-flow {track}",
                onclick: move |_| onchange.call(!checked),
                span { class: "absolute inset-y-[0.1875rem] rounded-full motion-safe:transition-[left,right,background-color] motion-safe:ease-flow {thumb}" }
            }
        }
    }
}
