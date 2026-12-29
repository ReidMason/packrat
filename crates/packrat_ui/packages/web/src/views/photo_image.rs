use std::rc::Rc;

use dioxus::prelude::*;

use crate::api_client;
use crate::photo::ObjectUrl;

type LoadedPhoto = Result<Rc<ObjectUrl>, String>;

/// Loads a photo that needs the bearer token, which a plain image URL can't send. It loads again
/// when `version` changes, keeping the last one until then.
pub fn use_photo(url: ReadSignal<String>, version: ReadSignal<u32>) -> Memo<Option<LoadedPhoto>> {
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

    // Until a changed URL loads, the resource still holds the previous photo.
    use_memo(move || {
        let loaded = loaded.read();
        let (loaded_url, image) = loaded.as_ref()?;
        (*loaded_url == url()).then(|| image.clone())
    })
}

#[component]
pub fn PhotoImage(
    url: ReadSignal<String>,
    alt: String,
    class: String,
    #[props(default)] version: ReadSignal<u32>,
) -> Element {
    let photo = use_photo(url, version);
    match photo() {
        Some(Ok(image)) => rsx! {
            img { class: "{class}", src: image.as_str(), alt: "{alt}" }
        },
        Some(Err(e)) => rsx! {
            p { class: "text-sm text-destructive", "{e}" }
        },
        None => rsx! {
            div { class: "{class} bg-well motion-safe:animate-pulse", role: "status", aria_label: "Loading photo" }
        },
    }
}
