//! Shared map helpers: city markers (drawn on the 3D globe overlay),
//! coastlines/country borders, the panel-bounds capture canvas and the
//! connecting spinner.

use std::sync::Arc;

use gpui::{
    Bounds, Canvas, Corners, PathBuilder, Pixels, Point, RenderImage, Styled, WeakEntity,
    canvas, point, px, rgb,
};

use crate::app::MullvadApp;

use crate::theme;

/// Vertical fraction of the map area where the globe/sphere projection
/// center sits (below the header, above the connection panel).
pub const CENTER_Y_FRAC: f32 = 0.38;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MarkerKind {
    /// Ordinary relay city dot.
    City,
    /// Every relay in the city is inactive: red dot.
    CityDown,
    /// Selected exit location.
    Selected,
    /// Current (connected/connecting) endpoint location.
    Current,
    /// Multihop entry relay (first hop).
    Entry,
    /// The user's real location (where the connection trace starts).
    Origin,
}

#[derive(Clone, Debug)]
pub struct CityMarker {
    pub lat: f64,
    pub lon: f64,
    pub kind: MarkerKind,
}

fn circle_path(builder: &mut PathBuilder, center: Point<Pixels>, r: Pixels) {
    builder.move_to(point(center.x + r, center.y));
    builder.arc_to(
        point(r, r),
        px(0.),
        false,
        false,
        point(center.x - r, center.y),
    );
    builder.arc_to(
        point(r, r),
        px(0.),
        false,
        false,
        point(center.x + r, center.y),
    );
    builder.close();
}

fn paint_circle(
    window: &mut gpui::Window,
    center: Point<Pixels>,
    r: Pixels,
    fill: Option<gpui::Hsla>,
    stroke_w: Option<Pixels>,
    stroke: Option<gpui::Hsla>,
) {
    if let Some(fill) = fill {
        let mut b = PathBuilder::fill();
        circle_path(&mut b, center, r);
        if let Ok(path) = b.build() {
            window.paint_path(path, fill);
        }
    }
    if let (Some(w), Some(stroke)) = (stroke_w, stroke) {
        let mut b = PathBuilder::stroke(w);
        circle_path(&mut b, center, r);
        if let Ok(path) = b.build() {
            window.paint_path(path, stroke);
        }
    }
}

/// Shared marker rendering (2D map + globe): soft shadow, white outline,
/// saturated interior for selected/current, expanding radar halo rings
/// for the emphasized markers, and a growth ring when hovered.
pub(crate) fn paint_marker(
    window: &mut gpui::Window,
    center: Point<Pixels>,
    kind: MarkerKind,
    pulse: f32,
    hovered: bool,
) {
    let scale: f32 = if hovered { 1.35 } else { 1.0 };
    let shadow_center = point(center.x + px(1.2), center.y + px(1.6));
    let alpha_col = |hex: u32, a: f32| -> gpui::Hsla {
        let mut c: gpui::Hsla = rgb(hex).into();
        c.a = a;
        c
    };
    match kind {
        MarkerKind::Entry => {
            // Same emphasized marker as the exit, but yellow so the
            // first hop reads distinctly even when the two hops are
            // close together (e.g. Toronto -> Detroit).
            let core = theme::MARKER_ENTRY;
            let halo_r = px((11.0 + pulse * 4.0) * scale);
            paint_circle(window, center, halo_r, Some(alpha_col(core, 0.16)), None, None);
            paint_circle(
                window,
                shadow_center,
                px(6.5 * scale),
                Some(alpha_col(0x000000, 0.3)),
                None,
                None,
            );
            paint_circle(
                window,
                center,
                px(6.5 * scale),
                Some(alpha_col(core, 0.5)),
                None,
                None,
            );
            paint_circle(
                window,
                center,
                px(4.0 * scale),
                Some(rgb(core).into()),
                Some(px(1.5)),
                Some(alpha_col(theme::WHITE, 0.95)),
            );
            paint_circle(
                window,
                center,
                px(1.8 * scale),
                Some(rgb(theme::WHITE).into()),
                None,
                None,
            );
        }
        MarkerKind::Origin => {
            // The chain origin: a bright white pin with a soft halo -
            // clearly "you", distinct from every server dot.
            let core = theme::MARKER_ORIGIN;
            let halo_r = px((12.0 + pulse * 4.0) * scale);
            paint_circle(window, center, halo_r, Some(alpha_col(core, 0.14)), None, None);
            paint_circle(
                window,
                shadow_center,
                px(5.5 * scale),
                Some(alpha_col(0x000000, 0.35)),
                None,
                None,
            );
            paint_circle(
                window,
                center,
                px(5.5 * scale),
                Some(rgb(core).into()),
                Some(px(1.6)),
                Some(alpha_col(theme::DARK_BLUE, 0.9)),
            );
            paint_circle(
                window,
                center,
                px(2.2 * scale),
                Some(rgb(theme::DARK_BLUE).into()),
                None,
                None,
            );
        }
        MarkerKind::CityDown => {
            let r = px(2.6 * scale);
            paint_circle(
                window,
                center,
                r,
                Some(alpha_col(theme::MARKER_UNSECURE, 0.85)),
                Some(px(1.0)),
                Some(alpha_col(theme::WHITE, 0.5)),
            );
        }
        MarkerKind::City => {
            // Quiet dot: ordinary cities stay subtle so the emphasized
            // markers dominate (official desktop globe shows one marker).
            // No shadow disc here - a city dot is 2.4px, the shadow was
            // invisible and cost a path per city per frame.
            let r = px(2.4 * scale);
            paint_circle(
                window,
                center,
                r,
                Some(alpha_col(theme::CHALK, 0.55)),
                Some(px(1.0)),
                Some(alpha_col(theme::WHITE, 0.35)),
            );
        }
        MarkerKind::Selected | MarkerKind::Current => {
            let core = if kind == MarkerKind::Selected {
                theme::MARKER_UNSECURE
            } else {
                theme::MARKER_SECURE
            };
            // Soft outer halo disc (official marker look).
            let halo_r = px((15.0 + pulse * 5.0) * scale);
            paint_circle(
                window,
                center,
                halo_r,
                Some(alpha_col(core, 0.20)),
                None,
                None,
            );
            // Radar rings expanding from the marker.
            for i in 0..2 {
                let ph = (pulse + i as f32 * 0.5) % 1.0;
                let r = px((7.0 + ph * 15.0) * scale);
                paint_circle(
                    window,
                    center,
                    r,
                    None,
                    Some(px(1.5)),
                    Some(alpha_col(core, (1.0 - ph) * 0.4)),
                );
            }
            // Translucent inner disc, then the solid core with a white
            // outline and center dot.
            paint_circle(
                window,
                shadow_center,
                px(8.0 * scale),
                Some(alpha_col(0x000000, 0.3)),
                None,
                None,
            );
            paint_circle(
                window,
                center,
                px(8.0 * scale),
                Some(alpha_col(core, 0.45)),
                None,
                None,
            );
            paint_circle(
                window,
                center,
                px(4.5 * scale),
                Some(rgb(core).into()),
                Some(px(1.5)),
                Some(alpha_col(theme::WHITE, 0.95)),
            );
            paint_circle(
                window,
                center,
                px(2.0 * scale),
                Some(rgb(theme::WHITE).into()),
                None,
                None,
            );
        }
    }
    if hovered {
        paint_circle(
            window,
            center,
            px(12.0),
            None,
            Some(px(1.5)),
            Some(alpha_col(theme::WHITE, 0.9)),
        );
    }
}

/// Transparent canvas overlay drawing city markers on top of the rasterized
/// landmass image. `pulse` is a 0..1 phase for the selected/current rings.
fn parse_strips(bytes: &[u8]) -> Vec<Vec<crate::globe::Vec3>> {
    let mut pos = 0usize;
    let read_u32 = |pos: &mut usize| -> u32 {
        let v = u32::from_le_bytes(bytes[*pos..*pos + 4].try_into().unwrap());
        *pos += 4;
        v
    };
    let n_strips = read_u32(&mut pos) as usize;
    let mut strips = Vec::with_capacity(n_strips);
    for _ in 0..n_strips {
        let n = read_u32(&mut pos) as usize;
        let mut strip = Vec::with_capacity(n);
        for _ in 0..n {
            let mut c = [0f32; 3];
            for slot in &mut c {
                *slot = f32::from_le_bytes(bytes[pos..pos + 4].try_into().unwrap());
                pos += 4;
            }
            strip.push(crate::globe::Vec3::new(c[0], c[1], c[2]));
        }
        strips.push(strip);
    }
    strips
}

/// Coastline polylines (unit-sphere points) derived at build time from
/// the land triangles' boundary edges; drawn as crisp vector strokes.
pub fn coastlines() -> &'static [Vec<crate::globe::Vec3>] {
    static COAST: std::sync::OnceLock<Vec<Vec<crate::globe::Vec3>>> = std::sync::OnceLock::new();
    COAST.get_or_init(|| parse_strips(include_bytes!(concat!(env!("OUT_DIR"), "/coast.bin"))))
}

/// Country border polylines from upstream's `countries.geo.json`
/// (the dataset the official iOS map outlines), rasterized to unit
/// sphere strips at build time.
pub fn country_borders() -> &'static [Vec<crate::globe::Vec3>] {
    static BORDERS: std::sync::OnceLock<Vec<Vec<crate::globe::Vec3>>> =
        std::sync::OnceLock::new();
    BORDERS.get_or_init(|| {
        parse_strips(include_bytes!(concat!(env!("OUT_DIR"), "/borders.bin")))
    })
}

/// A canvas filling the connection panel. Its prepaint callback gets
/// the panel's bounds for *this* frame, computes/selects the matching
/// blurred globe image through the app, reports the bounds for
/// hover/click routing, and its paint callback draws that blur at
/// exactly those bounds - as the panel's first child, underneath the
/// translucent card background and content.
///
/// This removes the old one-frame mismatch: previously the blur image
/// was built during render from `panel_bounds` captured by a canvas
/// in the *previous* frame, while the card was laid out at the new
/// size in the current frame, so during expand/collapse/drag the blur
/// visibly lagged and detached from the card.
pub fn panel_backdrop_canvas(
    frame: Arc<RenderImage>,
    dev_w: u32,
    dev_h: u32,
    map_bounds: Bounds<Pixels>,
    app: WeakEntity<MullvadApp>,
) -> Canvas<Option<Arc<RenderImage>>> {
    canvas(
        move |bounds, _window, cx| {
            let mut img = None;
            let _ = app.update(cx, |this, _cx| {
                this.panel_bounds = Some(bounds);
                img = this.panel_blur(&frame, dev_w, dev_h, bounds, map_bounds);
            });
            img.map(|(img, _rect)| img)
        },
        |bounds, img, window, _cx| {
            if let Some(img) = img {
                let radii = Corners::all(px(12.));
                let _ =
                    window.paint_image(bounds, bounds, radii, img, 0, false);
            }
        },
    )
    .w_full()
    .h_full()
}

/// Rotating arc spinner (connecting/disconnecting indicator, like the
/// official client's big spinner over the map). `phase` is 0..1 turns.
pub fn spinner_overlay(phase: f32, diameter: Pixels) -> Canvas<f32> {
    canvas(
        move |_bounds, _window, _cx| phase,
        move |bounds, phase, window, _cx| {
            let center = point(
                bounds.left() + bounds.size.width / 2.0,
                bounds.top() + bounds.size.height / 2.0,
            );
            let r = bounds.size.width / 2.0 - px(2.5);
            let start = phase * std::f32::consts::TAU;
            let span = 4.4f32;
            let mut b = PathBuilder::stroke(px(3.5));
            let n = 28;
            for i in 0..=n {
                let a = start + span * (i as f32 / n as f32);
                let p = point(center.x + r * a.cos(), center.y + r * a.sin());
                if i == 0 {
                    b.move_to(p);
                } else {
                    b.line_to(p);
                }
            }
            if let Ok(path) = b.build() {
                let mut col: gpui::Hsla = rgb(theme::WHITE).into();
                col.a = 0.92;
                window.paint_path(path, col);
            }
        },
    )
    .w(diameter)
    .h(diameter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn country_borders_parse() {
        let strips = country_borders();
        assert!(strips.len() > 100, "border strips missing: {}", strips.len());
        let total: usize = strips.iter().map(|s| s.len()).sum();
        assert!(total > 3000, "too few border points: {total}");
        // Belgium (50.85N, 4.35E) must have a border point nearby -
        // the small-European-countries case.
        let target = crate::globe::lat_lon_to_vec3(50.8503, 4.3517);
        let nearest = strips
            .iter()
            .flatten()
            .map(|p| p.sub(target).len())
            .fold(f32::INFINITY, f32::min);
        assert!(nearest < 0.03, "no border near Belgium: {nearest}");
    }

    #[test]
    fn coastlines_parse() {
        let strips = coastlines();
        assert!(!strips.is_empty(), "coastline strips missing");
        let total: usize = strips.iter().map(|s| s.len()).sum();
        assert!(total > 1000, "too few coastline points: {total}");
        for p in strips[0].iter().take(4) {
            assert!((p.len() - 1.0).abs() < 0.01, "point not on unit sphere");
        }
    }

}
