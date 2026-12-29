use dioxus::prelude::*;
use ui::Lightbox;

use super::photo_image::PhotoImage;

/// The photo's own shape up to a height, then the whole photo on a plain backing.
pub const FRAME: &str =
    "block aspect-[auto_4/3] max-h-[32rem] min-h-48 w-full rounded-panel bg-well object-contain";
/// Controls that sit on a photo, inside a `relative` parent.
pub const TOOLBAR: &str = "absolute right-3 bottom-3 flex max-w-[calc(100%-1.5rem)] flex-wrap items-center justify-end gap-1 rounded-card bg-popover p-1 text-sm shadow-overlay";
// Small photos are enlarged, so opening one never shows it smaller than the page does.
const WHOLE: &str = "block max-h-[calc(100dvh-3rem)] max-w-[calc(100vw-2rem)] object-contain sm:min-h-[min(40rem,calc(100dvh-3rem))]";

/// A whole photo that opens larger when clicked, with its controls on it.
#[component]
pub fn PhotoFrame(
    url: String,
    alt: String,
    #[props(default)] version: ReadSignal<u32>,
    #[props(default)] controls: Option<Element>,
) -> Element {
    let mut viewing = use_signal(|| false);
    rsx! {
        div {
            class: "relative",
            button {
                r#type: "button",
                aria_label: "View the photo larger",
                class: "block w-full cursor-zoom-in rounded-panel focus-ring",
                onclick: move |_| viewing.set(true),
                PhotoImage { url: url.clone(), alt: alt.clone(), class: FRAME, version }
            }
            if let Some(controls) = controls {
                div { class: TOOLBAR, {controls} }
            }
        }
        Lightbox {
            open: viewing,
            on_close: move |()| viewing.set(false),
            label: alt.clone(),
            if viewing() {
                PhotoImage { url, alt, class: WHOLE, version }
            }
        }
    }
}
