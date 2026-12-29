use dioxus::prelude::*;

use crate::{Slider, SliderKind};

/// Picks one of a few options, given as value and label.
#[component]
pub fn SegmentedControl(
    name: String,
    label: String,
    options: Vec<(String, String)>,
    value: String,
    onchange: EventHandler<String>,
) -> Element {
    let index = options.iter().position(|(option, _)| *option == value);
    rsx! {
        div {
            role: "radiogroup",
            aria_label: label,
            class: "rounded-full bg-well p-1",
            div {
                class: "relative grid auto-cols-fr grid-flow-col",
                Slider { kind: SliderKind::Row, index, count: options.len() }
                for (option, text) in options {
                    label {
                        key: "{option}",
                        class: "relative flex h-9 cursor-pointer items-center justify-center rounded-full px-4 text-sm font-medium text-muted-foreground not-has-checked:hover:text-foreground has-checked:text-primary-foreground has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-primary motion-safe:transition-colors motion-safe:duration-stretch-lead motion-safe:ease-flow",
                        input {
                            r#type: "radio",
                            class: "sr-only",
                            name: "{name}",
                            value: "{option}",
                            checked: option == value,
                            onchange: move |e| onchange.call(e.value()),
                        }
                        "{text}"
                    }
                }
            }
        }
    }
}
