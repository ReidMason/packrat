/// The day of a server timestamp, written the way the person's browser writes dates.
#[cfg(target_arch = "wasm32")]
pub fn local_date(timestamp: &str) -> String {
    let options = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&options, &"dateStyle".into(), &"medium".into());
    js_sys::Date::new(&timestamp.into())
        .to_locale_date_string("default", &options)
        .into()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn local_date(timestamp: &str) -> String {
    timestamp.to_string()
}
