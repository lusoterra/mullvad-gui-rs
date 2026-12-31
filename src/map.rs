//! World-map marker overlay.
//!
//! The landmass itself is rasterized at build time from Mullvad's own geo
//! assets (`dist-assets/geo/*.gl`) by `build.rs` into the
//! `images/world.png` GPUI asset (960x504, aspect matching the 320x168 map
//! box). This module draws the relay-city markers from the daemon's relay
//! list on top, at their true coordinates, using the same equirectangular
//! projection the rasterizer uses - so dots land exactly on their cities.

use gpui::{
    Bounds, Canvas, PathBuilder, Pixels, Point, Styled, WeakEntity, canvas, point, px, rgb,
};

use crate::app::MullvadApp;

use crate::theme;

fn wrap_lon_diff(d: f64) -> f64 {
    let mut d = d % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d
}

/// Project a geographic coordinate through the camera (center + zoom).
/// Zoom 1.0 shows the whole world width across the bounds.
pub const CENTER_Y_FRAC: f32 = 0.30;

/// Uniform pixels-per-degree scale for the 2D map: the smaller of the
/// width/360 and height/180 scales, so the landmass texture keeps its
/// true aspect at every zoom (markers and image always agree).
pub fn view_scale(bounds: Bounds<Pixels>, zoom: f64) -> Pixels {
    let sx = f32::from(bounds.size.width) / 360.0;
    let sy = f32::from(bounds.size.height) / 180.0;
    px(sx.min(sy) * zoom as f32)
}

pub fn project(
    lat: f64,
    lon: f64,
    bounds: Bounds<Pixels>,
    center_lat: f64,
    center_lon: f64,
    zoom: f64,
    center_y_frac: f32,
) -> Point<Pixels> {
    let scale_x = view_scale(bounds, zoom);
    let scale_y = scale_x;
    let cx = bounds.left() + bounds.size.width / 2.0;
    let cy = bounds.top() + bounds.size.height * center_y_frac;
    point(
        cx + (wrap_lon_diff(lon - center_lon) as f32) * scale_x,
        cy - ((lat - center_lat) as f32) * scale_y,
    )
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MarkerKind {
    /// Ordinary relay city dot.
    City,
    /// Selected exit location.
    Selected,
    /// Current (connected/connecting) endpoint location.
    Current,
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
        MarkerKind::City => {
            // Quiet dot: ordinary cities stay subtle so the emphasized
            // markers dominate (official desktop globe shows one marker).
            let r = px(2.4 * scale);
            paint_circle(window, shadow_center, r, Some(alpha_col(0x000000, 0.3)), None, None);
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

pub(crate) fn paint_polyline(
    window: &mut gpui::Window,
    run: &[Point<Pixels>],
    width: Pixels,
    color_hex: u32,
    alpha: f32,
) {
    if run.len() < 2 {
        return;
    }
    let mut b = PathBuilder::stroke(width);
    b.move_to(run[0]);
    for p in &run[1..] {
        b.line_to(*p);
    }
    if let Ok(path) = b.build() {
        let mut col: gpui::Hsla = rgb(color_hex).into();
        col.a = alpha;
        window.paint_path(path, col);
    }
}

pub fn marker_overlay(
    markers: Vec<CityMarker>,
    pulse: f32,
    hover: Option<(f64, f64)>,
    center_lat: f64,
    center_lon: f64,
    zoom: f64,
    center_y_frac: f32,
    bounds_out: Option<WeakEntity<MullvadApp>>,
) -> Canvas<(Vec<CityMarker>, f32, Option<(f64, f64)>, f64, f64, f64, f32)> {
    canvas(
        move |bounds, _window, cx| {
            if let Some(weak) = &bounds_out {
                let _ = weak.update(cx, |this, _| {
                    this.map_bounds = Some(bounds);
                });
            }
            (
                markers.clone(),
                pulse,
                hover,
                center_lat,
                center_lon,
                zoom,
                center_y_frac,
            )
        },
        move |bounds,
              (markers, pulse, hover, center_lat, center_lon, zoom, center_y_frac): (
            Vec<CityMarker>,
            f32,
            Option<(f64, f64)>,
            f64,
            f64,
            f64,
            f32,
        ),
              window,
              _cx| {
            // Country borders, then vector coastlines (always crisp).
            for strip in country_borders() {
                let mut run: Vec<Point<Pixels>> = Vec::new();
                for p in strip {
                    let (la, lo) = crate::globe::vec3_to_lat_lon(*p);
                    let sp = project(la, lo, bounds, center_lat, center_lon, zoom, center_y_frac);
                    if sp.x < bounds.left() - px(40.)
                        || sp.x > bounds.right() + px(40.)
                        || sp.y < bounds.top() - px(40.)
                        || sp.y > bounds.bottom() + px(40.)
                    {
                        paint_polyline(window, &run, px(1.1), 0x0A1B2A, 0.8);
                        run.clear();
                    } else {
                        run.push(sp);
                    }
                }
                paint_polyline(window, &run, px(1.1), 0x0A1B2A, 0.8);
            }
            for strip in coastlines() {
                let mut run: Vec<Point<Pixels>> = Vec::new();
                for p in strip {
                    let (la, lo) = crate::globe::vec3_to_lat_lon(*p);
                    let sp = project(la, lo, bounds, center_lat, center_lon, zoom, center_y_frac);
                    if sp.x < bounds.left() - px(40.)
                        || sp.x > bounds.right() + px(40.)
                        || sp.y < bounds.top() - px(40.)
                        || sp.y > bounds.bottom() + px(40.)
                    {
                        paint_polyline(window, &run, px(1.6), 0x081726, 0.95);
                        run.clear();
                    } else {
                        run.push(sp);
                    }
                }
                paint_polyline(window, &run, px(1.6), 0x081726, 0.95);
            }
            for marker in &markers {
                let center = project(
                    marker.lat,
                    marker.lon,
                    bounds,
                    center_lat,
                    center_lon,
                    zoom,
                    center_y_frac,
                );
                // Cull markers well outside the visible area.
                if center.x < bounds.left() - px(40.)
                    || center.x > bounds.right() + px(40.)
                    || center.y < bounds.top() - px(40.)
                    || center.y > bounds.bottom() + px(40.)
                {
                    continue;
                }
                let hovered = hover.is_some_and(|(la, lo)| la == marker.lat && lo == marker.lon);
                paint_marker(window, center, marker.kind, pulse, hovered);
            }
        },
    )
    .w_full()
    .h_full()
}

/// Invisible full-size canvas whose only job is reporting its bounds
/// (used to know where the connection panel sits, for hover/click
/// routing on the map underneath it).
pub fn bounds_canvas(bounds_out: WeakEntity<MullvadApp>) -> Canvas<()> {
    canvas(
        move |bounds, _window, cx| {
            let _ = bounds_out.update(cx, |this, _| {
                this.panel_bounds = Some(bounds);
            });
        },
        |_, _, _, _| {},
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
    use gpui::{Bounds, Pixels, point, px, size};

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

    #[test]
    fn project_known_cities() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(360.), px(180.)));
        // Gothenburg (57.7, 12.0): x = (192/360)*360 = 192, y = (32.3/180)*180 = 32.3
        let p = project(57.7089, 11.9746, bounds, 0.0, 0.0, 1.0, 0.5);
        assert!((f32::from(p.x) - 192.0).abs() < 0.5);
        assert!((f32::from(p.y) - 32.3).abs() < 0.5);
        // Sydney (-33.9, 151.2)
        let p = project(-33.8688, 151.2093, bounds, 0.0, 0.0, 1.0, 0.5);
        assert!((f32::from(p.x) - 331.2).abs() < 0.5);
        assert!((f32::from(p.y) - 123.9).abs() < 0.5);
        // Zoomed in 4x on Gothenburg, Gothenburg is at the center.
        let p = project(57.7089, 11.9746, bounds, 57.7089, 11.9746, 4.0, 0.5);
        assert!((f32::from(p.x) - 180.0).abs() < 0.5);
        assert!((f32::from(p.y) - 90.0).abs() < 0.5);
        let _ = Pixels::default();
    }
}
