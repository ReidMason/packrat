use dioxus::prelude::*;

use crate::Spinner;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Primary,
    Outline,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// Button styling for elements that are not a `Button`, such as a router `Link`.
pub fn button_class(variant: ButtonVariant, size: ButtonSize) -> String {
    let variant = match variant {
        ButtonVariant::Primary => {
            "bg-primary text-primary-foreground hover:bg-primary/90 active:bg-primary/80"
        }
        ButtonVariant::Outline => "border border-input hover:bg-accent active:bg-foreground/15",
        ButtonVariant::Ghost => "hover:bg-accent active:bg-foreground/15",
        ButtonVariant::Destructive => {
            "bg-destructive text-destructive-foreground hover:bg-destructive/90 active:bg-destructive/80"
        }
    };
    let size = match size {
        ButtonSize::Small => "h-8 px-3 text-sm",
        ButtonSize::Medium => "h-10 px-4 text-sm",
        ButtonSize::Large => "h-12 px-6 text-base",
    };
    format!(
        "relative inline-flex shrink-0 items-center justify-center gap-2 rounded-full font-medium whitespace-nowrap focus-ring disabled:cursor-not-allowed motion-safe:transition-[color,background-color,scale] motion-safe:duration-press motion-safe:ease-flow motion-safe:active:scale-[0.97] {variant} {size}"
    )
}

#[component]
pub fn Button(
    #[props(default)] variant: ButtonVariant,
    #[props(default)] size: ButtonSize,
    #[props(default)] loading: bool,
    #[props(default)] disabled: bool,
    #[props(default)] submit: bool,
    #[props(default)] onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let faded = if disabled && !loading {
        "opacity-60"
    } else {
        ""
    };
    rsx! {
        button {
            r#type: if submit { "submit" } else { "button" },
            class: "{button_class(variant, size)} {faded}",
            disabled: disabled || loading,
            aria_busy: loading,
            onclick: move |e| onclick.call(e),
            span {
                class: if loading { "inline-flex items-center gap-2 opacity-0" } else { "inline-flex items-center gap-2" },
                {children}
            }
            if loading {
                span {
                    class: "absolute inset-0 flex items-center justify-center",
                    Spinner {}
                }
            }
        }
    }
}
