//! Whether the app is light or dark, and its palette. The stylesheet follows the system unless `data-theme` is set.
use dioxus::prelude::*;

#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const THEME_KEY: &str = "packrat_theme_v1";
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
const PALETTE_KEY: &str = "packrat_palette_v1";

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

/// The colours of the app. Each has its tokens under `data-palette` in `input.css`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Palette {
    #[default]
    Crate,
    Pine,
    Label,
    Blanket,
    Cardboard,
    CatppuccinMocha,
    Dracula,
}

impl Palette {
    pub const ALL: [Self; 7] = [
        Self::Crate,
        Self::Pine,
        Self::Label,
        Self::Blanket,
        Self::Cardboard,
        Self::CatppuccinMocha,
        Self::Dracula,
    ];

    pub fn slug(self) -> &'static str {
        match self {
            Self::Crate => "crate",
            Self::Pine => "pine",
            Self::Label => "label",
            Self::Blanket => "blanket",
            Self::Cardboard => "cardboard",
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::Dracula => "dracula",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Crate => "Crate",
            Self::Pine => "Pine",
            Self::Label => "Label",
            Self::Blanket => "Blanket",
            Self::Cardboard => "Cardboard",
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::Dracula => "Dracula",
        }
    }

    /// Whether the palette has no light version.
    pub fn always_dark(self) -> bool {
        matches!(self, Self::CatppuccinMocha | Self::Dracula)
    }

    /// Anything unknown gets the default palette.
    pub fn from_slug(slug: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|palette| palette.slug() == slug)
            .unwrap_or_default()
    }
}

pub fn stored() -> Theme {
    read(THEME_KEY)
        .map(|slug| Theme::from_slug(&slug))
        .unwrap_or_default()
}

pub fn stored_palette() -> Palette {
    read(PALETTE_KEY)
        .map(|slug| Palette::from_slug(&slug))
        .unwrap_or_default()
}

fn read(key: &str) -> Option<String> {
    #[cfg(target_arch = "wasm32")]
    {
        web_sys::window()?
            .local_storage()
            .ok()??
            .get_item(key)
            .ok()?
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = key;
        None
    }
}

fn store(key: &str, slug: &str) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) =
        web_sys::window().and_then(|window| window.local_storage().ok().flatten())
    {
        let _ = storage.set_item(key, slug);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = (key, slug);
}

pub fn apply(theme: Theme, palette: Palette) {
    document::eval(&format!(
        "Object.assign(document.documentElement.dataset, {{ theme: '{}', palette: '{}' }})",
        theme.slug(),
        palette.slug()
    ));
}

/// Saves the theme and opens it as a circle from the checked option of the `control` radio group.
pub fn change(theme: Theme, control: &str) {
    store(THEME_KEY, theme.slug());
    open("theme", theme.slug(), control);
}

/// Saves the palette and opens it as a circle from the checked option of the `control` radio group.
pub fn change_palette(palette: Palette, control: &str) {
    store(PALETTE_KEY, palette.slug());
    open("palette", palette.slug(), control);
}

fn open(attribute: &str, slug: &str, control: &str) {
    document::eval(&format!(
        r#"
        const root = document.documentElement;
        const update = () => {{ root.dataset.{attribute} = "{slug}"; }};
        const control = document.querySelector('input[name="{control}"][value="{slug}"]')?.parentElement;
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
        "#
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

    #[test]
    fn a_saved_palette_is_read_back() {
        for palette in Palette::ALL {
            assert_eq!(Palette::from_slug(palette.slug()), palette);
        }
    }

    #[test]
    fn an_unknown_palette_becomes_the_default() {
        assert_eq!(Palette::from_slug("plum"), Palette::Crate);
    }

    #[test]
    fn every_palette_has_colours() {
        let stylesheet = include_str!("../../ui/input.css");
        for palette in Palette::ALL {
            let selector = format!("[data-palette=\"{}\"] {{", palette.slug());
            let (_, rules) = stylesheet.split_once(&selector).unwrap();
            let (rules, _) = rules.split_once('}').unwrap();
            assert!(rules.contains("--primary:"));
            assert_eq!(rules.contains("color-scheme: dark;"), palette.always_dark());
        }
    }
}
