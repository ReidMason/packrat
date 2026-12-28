#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Tone {
    #[default]
    Neutral,
    Success,
    Warning,
    Info,
    Destructive,
}

impl Tone {
    /// Fill, edge and text. Text mixes the tone into the foreground so it stays readable on the fill.
    pub(crate) fn surface(self) -> &'static str {
        match self {
            Self::Neutral => "border-border bg-well text-foreground",
            Self::Success => "border-success/35 bg-success/14 text-[color-mix(in_oklab,var(--success)_45%,var(--foreground))]",
            Self::Warning => "border-warning/45 bg-warning/18 text-[color-mix(in_oklab,var(--warning)_35%,var(--foreground))]",
            Self::Info => "border-info/30 bg-info/12 text-[color-mix(in_oklab,var(--info)_55%,var(--foreground))]",
            Self::Destructive => "border-destructive/30 bg-destructive/12 text-[color-mix(in_oklab,var(--destructive)_55%,var(--foreground))]",
        }
    }
}
