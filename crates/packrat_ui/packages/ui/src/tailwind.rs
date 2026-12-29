use dioxus::prelude::*;

const GEIST_LATIN: Asset = asset!("/assets/geist-latin.woff2");
const GEIST_LATIN_EXT: Asset = asset!("/assets/geist-latin-ext.woff2");

// Declared here because the stylesheet can't know the hashed names the fonts are served under.
fn font_faces() -> String {
    [
        (
            GEIST_LATIN,
            "U+0000-00FF,U+0131,U+0152-0153,U+02BB-02BC,U+02C6,U+02DA,U+02DC,U+0304,U+0308,U+0329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD",
        ),
        (
            GEIST_LATIN_EXT,
            "U+0100-02BA,U+02BD-02C5,U+02C7-02CC,U+02CE-02D7,U+02DD-02FF,U+0304,U+0308,U+0329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C0,U+2113,U+2C60-2C7F,U+A720-A7FF",
        ),
    ]
    .map(|(font, range)| {
        format!(
            "@font-face{{font-family:'Geist Variable';font-weight:100 900;font-display:swap;src:url({font}) format('woff2');unicode-range:{range}}}"
        )
    })
    .concat()
}

#[component]
pub fn TailwindConfig(children: Element) -> Element {
    rsx! {
        document::Stylesheet {
            href: asset!("/assets/tailwind.css"),
        }
        document::Style { {font_faces()} }
        div {
            class: "min-h-dvh bg-background font-sans text-foreground antialiased",
            {children}
        }
    }
}
