pub mod icons;
pub mod popover;
pub mod settings;

use gpui::{rgb, rgba, Hsla};

/// 1:1 macOS `Theme.swift` proportions scaled 0.8x for Windows 96-DPI ergonomics,
/// with balanced bottom breathing room so nothing touches the bottom window edge.
pub const POPOVER_WIDTH: f32 = 448.0;
pub const HEADER_HEIGHT: f32 = 62.0;
pub const STATUS_HEIGHT: f32 = 38.0;
pub const PANEL_HEIGHT: f32 = 172.0;

pub const POPOVER_COLLAPSED_HEIGHT: f32 = HEADER_HEIGHT + 1.0 + STATUS_HEIGHT + 12.0;
pub const POPOVER_EXPANDED_HEIGHT: f32 = HEADER_HEIGHT + 1.0 + STATUS_HEIGHT + 1.0 + PANEL_HEIGHT + 12.0;

pub fn bg_root() -> Hsla {
    rgb(0x000000).into()
}

pub fn surface() -> Hsla {
    rgba(0xffffff12).into()
}

pub fn surface_hover() -> Hsla {
    rgba(0xffffff1c).into()
}

pub fn surface_button() -> Hsla {
    rgb(0x525256).into()
}

pub fn surface_button_hover() -> Hsla {
    rgb(0x636368).into()
}

pub fn bg_panel_card() -> Hsla {
    rgb(0x08080a).into()
}

pub fn stroke() -> Hsla {
    rgba(0xffffff1c).into()
}

pub fn separator() -> Hsla {
    rgba(0xffffff14).into()
}

pub fn text_primary() -> Hsla {
    rgba(0xfffffff0).into()
}

pub fn text_secondary() -> Hsla {
    rgba(0xffffff94).into()
}

pub fn text_muted() -> Hsla {
    rgba(0xffffff60).into()
}

pub fn accent_blue() -> Hsla {
    rgb(0x0a84ff).into()
}

pub fn accent_blue_hover() -> Hsla {
    rgb(0x2492ff).into()
}

pub fn status_running() -> Hsla {
    rgb(0x52d985).into()
}

pub fn status_loading() -> Hsla {
    rgb(0xffad47).into()
}

pub fn status_error() -> Hsla {
    rgb(0xff6b61).into()
}

pub fn status_stopped() -> Hsla {
    rgba(0xffffff4d).into()
}
