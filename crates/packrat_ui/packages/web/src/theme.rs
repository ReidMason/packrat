//! Whether the app is light or dark. The stylesheet follows the system unless `data-theme` is set.
use dioxus::prelude::*;

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const THEME_KEY: &str = "packrat_theme_v1";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn slug(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    /// Anything unknown follows the system.
    pub fn from_slug(slug: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|theme| theme.slug() == slug)
            .unwrap_or_default()
    }
}

pub fn stored() -> Theme {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()
            .and_then(|window| window.local_storage().ok().flatten())
            .and_then(|storage| storage.get_item(THEME_KEY).ok().flatten())
            .map(|slug| Theme::from_slug(&slug))
            .unwrap_or_default()
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        Theme::default()
    }
}

fn store(theme: Theme) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) =
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    {
        let _ = storage.set_item(THEME_KEY, theme.slug());
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = theme;
}

pub fn apply(theme: Theme) {
    document::eval(&format!(
        "document.documentElement.dataset.theme = '{}'",
        theme.slug()
    ));
}

/// Saves the theme and opens it as a circle from the checked option of the `control` radio group.
pub fn change(theme: Theme, control: &str) {
    store(theme);
    document::eval(&format!(
        r#"
        const root = document.documentElement;
        const update = () => {{ root.dataset.theme = "{theme}"; }};
        const control = document.querySelector('input[name="{control}"][value="{theme}"]')?.parentElement;
        const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
        if (!control || still || !document.startViewTransition) {{
            update();
        }} else {{
            const {{ x, y, width, height }} = control.getBoundingClientRect();
            root.style.setProperty("--theme-change-x", `${{x + width / 2}}px`);
            root.style.setProperty("--theme-change-y", `${{y + height / 2}}px`);
            root.dataset.themeChange = "";
            const transition = document.startViewTransition(update);
            window.packratThemeChange = transition;
            const done = () => {{
                if (window.packratThemeChange === transition) delete root.dataset.themeChange;
            }};
            transition.ready.catch(() => {{}});
            transition.finished.then(done, done);
        }}
        "#,
        theme = theme.slug(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_theme_is_read_back() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_slug(theme.slug()), theme);
        }
    }

    #[test]
    fn an_unknown_theme_follows_the_system() {
        assert_eq!(Theme::from_slug("sepia"), Theme::System);
    }
}
