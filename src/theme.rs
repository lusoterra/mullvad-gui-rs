//! Design tokens copied from the upstream Electron app
//! (desktop/packages/mullvad-vpn/src/renderer/lib/foundations/tokens/color-tokens.ts)
//! so the native GUI matches the original look and feel.

use gpui::{Hsla, rgba};

pub const FONT_FAMILY: &str = "Open Sans";

pub fn a(hex: u32, alpha: f32) -> Hsla {
    // GPUI `rgba()` takes 0xRRGGBBAA; our tokens are 0xRRGGBB.
    let mut col: Hsla = rgba((hex << 8) | 0xFF).into();
    col.a = alpha;
    col
}

// Brand colors
pub const BLUE: u32 = 0x294D73;
pub const DARK_BLUE: u32 = 0x192E45;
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

#[allow(dead_code)]
pub const YELLOW: u32 = 0xFFD524;
pub const FUR: u32 = 0xD2943B;

pub const WHITE: u32 = 0xFFFFFF;

/// Location-list hierarchy tints (Select location): countries are
/// bright, cities a step down, servers a step below that - matching
/// the official client's dimmer-per-level rows so the tree reads at
/// a glance.
pub const LOC_COUNTRY: u32 = 0xFFFFFF;
pub const LOC_CITY: u32 = 0xDCE8F5;
pub const LOC_SERVER: u32 = 0x9DB4CC;
pub const LOC_SERVER_DOWN: u32 = 0xE34039;

// Globe / map colors (renderer/lib/3dmap.ts)
pub const SPACE: u32 = 0x0A1923;
pub const MARKER_SECURE: u32 = 0x44AD4D; // [0.267, 0.678, 0.302]
pub const MARKER_UNSECURE: u32 = 0xE34039; // [0.89, 0.251, 0.224]
/// Multihop entry relay (first hop): distinct from the green exit so
/// close-together hops stay readable.
pub const MARKER_ENTRY: u32 = 0xFFD524;
/// The user's real location (chain origin).
pub const MARKER_ORIGIN: u32 = 0xF8F7F1;

// Semantic helpers
pub fn text_secondary() -> Hsla {
    a(WHITE, 0.6)
}
pub fn divider_color() -> Hsla {
    a(WHITE, 0.2)
}

/// Window metrics from shared/constants/dimensions.ts (content box).
/// The outer window is the content box plus a transparent frame on
/// every side, inside which the app card draws its border and drop
/// shadow (layer-shell surfaces get no compositor border/shadow).
pub const CONTENT_W: f32 = 320.0;
pub const CONTENT_H: f32 = 568.0;
pub const WINDOW_FRAME: f32 = 8.0;
pub const WINDOW_W: f32 = CONTENT_W + WINDOW_FRAME * 2.0;
pub const WINDOW_H: f32 = CONTENT_H + WINDOW_FRAME * 2.0;
pub const HEADER_H: f32 = 68.0;
