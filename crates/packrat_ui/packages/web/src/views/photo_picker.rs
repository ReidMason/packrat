use std::rc::Rc;

use dioxus::html::FileData;
use dioxus::prelude::*;

use crate::photo::{empty_file_input, ObjectUrl};

const BUTTON: &str = "h-10 cursor-pointer items-center rounded-full border border-input px-4 text-sm font-medium hover:bg-accent active:bg-foreground/15 has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-primary has-disabled:cursor-not-allowed has-disabled:opacity-60 motion-safe:transition-[background-color,scale] motion-safe:duration-press motion-safe:ease-flow motion-safe:active:scale-[0.97]";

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
            class: "flex flex-wrap gap-2",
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
                class: "h-48 w-full rounded-well bg-well object-contain",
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
