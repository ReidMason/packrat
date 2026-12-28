use std::rc::Rc;

use dioxus::prelude::*;

use crate::api_client;
use crate::photo::ObjectUrl;

/// Shows a photo that needs the bearer token, which a plain image URL can't send.
#[component]
pub fn PhotoImage(
    url: ReadSignal<String>,
    alt: String,
    class: String,
    /// Loads the photo again when this changes. The last one stays on screen until then.
    #[props(default)]
    version: ReadSignal<u32>,
) -> Element {
    let auth_token = use_context::<Signal<Option<String>>>();

    let loaded = use_resource(move || {
        let url = url();
        let _ = version();
        let token = auth_token();
        async move {
            let image = match api_client::fetch_photo(&url, token.as_deref()).await {
                Ok(photo) => ObjectUrl::new(&photo).map(Rc::new),
                Err(e) => Err(e),
            };
            (url, image)
        }
    });

    let loaded = loaded.read();
    // Until a changed URL loads, the resource still holds the previous photo.
    match loaded
        .as_ref()
        .filter(|(loaded_url, _)| *loaded_url == url())
    {
        Some((_, Ok(image))) => rsx! {
            img { class: "{class}", src: image.as_str(), alt: "{alt}" }
        },
        Some((_, Err(e))) => rsx! {
            p { class: "text-sm text-ui-error", "{e}" }
        },
        None => rsx! {
            div { class: "{class} animate-pulse bg-ui-bg-dim", aria_label: "Loading photo" }
        },
    }
}
