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

pub fn project(
    lat: f64,
    lon: f64,
    bounds: Bounds<Pixels>,
    center_lat: f64,
    center_lon: f64,
    zoom: f64,
    center_y_frac: f32,
) -> Point<Pixels> {
    let scale_x = bounds.size.width / 360.0 * zoom as f32;
    let scale_y = bounds.size.height / 180.0 * zoom as f32;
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

/// Transparent canvas overlay drawing city markers on top of the rasterized
/// landmass image. `pulse` is a 0..1 phase for the selected/current rings.
pub fn marker_overlay(
    markers: Vec<CityMarker>,
    pulse: f32,
    center_lat: f64,
    center_lon: f64,
    zoom: f64,
    center_y_frac: f32,
    bounds_out: Option<WeakEntity<MullvadApp>>,
) -> Canvas<(Vec<CityMarker>, f64, f64, f64, f32)> {
    canvas(
        move |bounds, _window, cx| {
            if let Some(weak) = &bounds_out {
                let _ = weak.update(cx, |this, _| {
                    this.map_bounds = Some(bounds);
                });
            }
            (markers.clone(), center_lat, center_lon, zoom, center_y_frac)
        },
        move |bounds,
              (markers, center_lat, center_lon, zoom, center_y_frac): (
            Vec<CityMarker>,
            f64,
            f64,
            f64,
            f32,
        ),
              window,
              _cx| {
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
                match marker.kind {
                    MarkerKind::City => {
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, px(2.2));
                        if let Ok(path) = b.build() {
                            let mut col: gpui::Hsla = rgb(theme::CHALK).into();
                            col.a = 0.75;
                            window.paint_path(path, col);
                        }
                    }
                    MarkerKind::Selected => {
                        let r = px(6.0 + pulse * 5.0);
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, r);
                        if let Ok(path) = b.build() {
                            let mut col: gpui::Hsla = rgb(theme::MARKER_UNSECURE).into();
                            col.a = 0.35 * (1.0 - pulse);
                            window.paint_path(path, col);
                        }
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, px(4.5));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, rgb(theme::MARKER_UNSECURE));
                        }
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, px(2.0));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, rgb(theme::WHITE));
                        }
                    }
                    MarkerKind::Current => {
                        let r = px(7.0 + pulse * 6.0);
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, r);
                        if let Ok(path) = b.build() {
                            let mut col: gpui::Hsla = rgb(theme::MARKER_SECURE).into();
                            col.a = 0.4 * (1.0 - pulse);
                            window.paint_path(path, col);
                        }
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, px(5.0));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, rgb(theme::MARKER_SECURE));
                        }
                        let mut b = PathBuilder::fill();
                        circle_path(&mut b, center, px(2.2));
                        if let Ok(path) = b.build() {
                            window.paint_path(path, rgb(theme::WHITE));
                        }
                    }
                }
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
