use std::sync::atomic::{AtomicUsize, Ordering};

use dioxus::prelude::*;

static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn use_element_id(prefix: &str) -> String {
    use_hook(|| format!("{prefix}-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed)))
}
