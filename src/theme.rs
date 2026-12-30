//! Design tokens copied from the upstream Electron app
//! (desktop/packages/mullvad-vpn/src/renderer/lib/foundations/tokens/color-tokens.ts)
//! so the native GUI matches the original look and feel.

use gpui::{Hsla, Rgba, rgb, rgba};

pub const FONT_FAMILY: &str = "Open Sans";

pub fn c(hex: u32) -> Rgba {
    rgb(hex)
}

pub fn a(hex: u32, alpha: f32) -> Hsla {
    // GPUI `rgba()` takes 0xRRGGBBAA; our tokens are 0xRRGGBB.
    let mut col: Hsla = rgba((hex << 8) | 0xFF).into();
    col.a = alpha;
    col
}

// Brand colors
pub const BLUE: u32 = 0x294D73;
pub const DARK_BLUE: u32 = 0x192E45;
pub const DARKER_BLUE: u32 = 0x101823;
pub const BLUE_10: u32 = 0x1B314A;
pub const BLUE_20: u32 = 0x1E3A56;
pub const BLUE_40: u32 = 0x24466A;
pub const BLUE_60: u32 = 0x2B5280;
pub const BLUE_80: u32 = 0x26476A;

pub const CHALK: u32 = 0xF8F7F1;

pub const GREEN: u32 = 0x44AD4D;
pub const GREEN_80: u32 = 0x3B944B;
pub const GREEN_40: u32 = 0x2A6148;

pub const RED: u32 = 0xE34039;
pub const NEW_RED: u32 = 0xEB5D40;
pub const RED_80: u32 = 0xBB3C3B;
pub const RED_40: u32 = 0x6A3540;

pub const YELLOW: u32 = 0xFFD524;
pub const FUR: u32 = 0xD2943B;
pub const NOSE: u32 = 0xFFCD86;

pub const WHITE: u32 = 0xFFFFFF;
pub const BLACK: u32 = 0x000000;

// Globe / map colors (renderer/lib/3dmap.ts)
pub const SPACE: u32 = 0x0A1923;
pub const LAND: u32 = 0x294D73; // [0.16, 0.302, 0.45]
pub const OCEAN: u32 = 0x192E45; // [0.098, 0.18, 0.271]
pub const MARKER_SECURE: u32 = 0x44AD4D; // [0.267, 0.678, 0.302]
pub const MARKER_UNSECURE: u32 = 0xE34039; // [0.89, 0.251, 0.224]

// Semantic helpers
pub fn bg_main() -> Rgba {
    c(DARK_BLUE)
}
pub fn bg_container() -> Rgba {
    c(BLUE_10)
}
pub fn bg_button() -> Rgba {
    c(BLUE_80)
}
pub fn bg_hover() -> Rgba {
    c(BLUE_40)
}
pub fn text_primary() -> Rgba {
    c(WHITE)
}
pub fn text_secondary() -> Hsla {
    a(WHITE, 0.6)
}
pub fn text_muted() -> Hsla {
    a(WHITE, 0.4)
}
pub fn divider_color() -> Hsla {
    a(WHITE, 0.2)
}
pub fn error() -> Rgba {
    c(RED)
}
pub fn error_new() -> Rgba {
    c(NEW_RED)
}
pub fn warning() -> Rgba {
    c(YELLOW)
}
pub fn success() -> Rgba {
    c(GREEN)
}

/// Window metrics from shared/constants/dimensions.ts (content box).
pub const WINDOW_W: f32 = 320.0;
pub const WINDOW_H: f32 = 568.0;
pub const HEADER_H: f32 = 68.0;
