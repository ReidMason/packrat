//! This crate contains all shared UI for the workspace. `DESIGN.md` explains the look.
mod tailwind;
pub use tailwind::TailwindConfig;

mod alert;
pub use alert::Alert;

mod badge;
pub use badge::Badge;

mod button;
pub use button::{button_class, Button, ButtonSize, ButtonVariant};

mod card;
pub use card::Card;

mod copy_field;
pub use copy_field::CopyField;

mod dialog;
pub use dialog::Dialog;

mod element_id;

mod empty_state;
pub use empty_state::EmptyState;

mod field;
pub use field::{Field, CONTROL};

mod icon;
pub use icon::{Icon, Shape};

mod lightbox;
pub use lightbox::Lightbox;

mod list;
pub use list::{List, ListItem, ROW_LINK};

mod loading;
pub use loading::{Skeleton, Spinner};

mod page;
pub use page::{Page, PageHeader, PageWidth};

mod reveal;
pub use reveal::Reveal;

mod segmented;
pub use segmented::SegmentedControl;

mod search_field;
pub use search_field::SearchField;

mod slider;
pub use slider::{Slider, SliderKind};

mod switch;
pub use switch::Switch;

mod tone;
pub use tone::Tone;

mod hero;
pub use hero::Hero;

mod navbar;
pub use navbar::Navbar;

#[cfg(feature = "demo_echo")]
mod echo;
#[cfg(feature = "demo_echo")]
pub use echo::Echo;
