use std::rc::Rc;

use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::photo::{empty_file_input, ObjectUrl};

const BUTTON: &str = "items-center rounded-lg border border-ui-primary px-4 py-2.5 text-sm font-medium text-ui-primary cursor-pointer hover:bg-ui-primary/10 focus-within:ring-2 focus-within:ring-ui-secondary has-disabled:opacity-50 has-disabled:cursor-default";

/// A photo someone has picked but not uploaded yet.
#[derive(Clone)]
pub struct PickedPhoto {
    pub file: FileData,
    pub preview: Option<Rc<ObjectUrl>>,
}

impl From<FileData> for PickedPhoto {
    fn from(file: FileData) -> Self {
        let preview = ObjectUrl::of_file(&file).map(Rc::new);
        Self { file, preview }
    }
}

/// Buttons to take a photo, on devices with a touchscreen, or choose existing ones.
#[component]
pub fn PhotoButtons(
    label: String,
    #[props(default)] multiple: bool,
    #[props(default)] disabled: bool,
    on_pick: EventHandler<Vec<FileData>>,
) -> Element {
    let on_choose = move |evt: FormEvent| {
        let files = evt.files();
        if !files.is_empty() {
            on_pick.call(files);
        }
    };

    rsx! {
        div {
            class: "flex flex-wrap gap-3",
            label {
                class: "hidden pointer-coarse:inline-flex {BUTTON}",
                "Take photo"
                input {
                    class: "sr-only",
                    r#type: "file",
                    accept: "image/*",
                    capture: "environment",
                    disabled,
                    onclick: empty_file_input,
                    onchange: on_choose,
                }
            }
            label {
                class: "inline-flex {BUTTON}",
                "{label}"
                input {
                    class: "sr-only",
                    r#type: "file",
                    accept: "image/*",
                    multiple,
                    disabled,
                    onclick: empty_file_input,
                    onchange: on_choose,
                }
            }
        }
    }
}

/// Picks one photo and shows it. The caller uploads it.
#[component]
pub fn PhotoPicker(
    label: String,
    picked: Signal<Option<PickedPhoto>>,
    #[props(default)] disabled: bool,
) -> Element {
    let preview = picked().and_then(|photo| photo.preview);
    rsx! {
        if let Some(preview) = preview {
            img {
                class: "h-48 w-full rounded-lg bg-ui-bg-dim object-contain",
                src: preview.as_str(),
                alt: "Chosen photo",
            }
        }
        PhotoButtons {
            label: if picked.read().is_some() { "Choose another".to_string() } else { label },
            disabled,
            on_pick: move |files: Vec<FileData>| {
                picked.set(files.into_iter().next().map(PickedPhoto::from));
            },
        }
    }
}
