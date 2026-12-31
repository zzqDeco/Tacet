pub mod badge;
pub mod banner;
pub mod button;
pub mod context_menu;
pub mod list_item;
pub mod modal;
pub mod popover;
pub mod search_header;
pub mod section_header;
pub mod splitter;
pub mod status_bar;

use gpui::{App, MouseDownEvent, Window};

/// Standard GPUI mouse-down callback accepting `cx.listener(...)` closures directly.
pub type MouseDownCallback = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App) + 'static>;

pub use badge::{BadgeTone, DotTone, KbdBadge, PillBadge, StatusDot};
pub use banner::BannerStrip;
pub use button::{ActionChipButton, ActionChipVariant, IconButton};
pub use context_menu::{ContextMenuItem, MenuDivider};
pub use list_item::ListItem;
pub use modal::ModalCard;
pub use popover::{clamp_popover_origin, PopoverAnchor, PopoverSurface};
pub use search_header::SearchHeader;
pub use section_header::SectionHeader;
pub use splitter::SplitDivider;
pub use status_bar::{ChromeDivider, StatusBarShell, StatusItem, StatusTone};
