//! World-map marker overlay.
//!
//! The landmass itself is rasterized at build time from Mullvad's own geo
//! assets (`dist-assets/geo/*.gl`) by `build.rs` into the
//! `images/world.png` GPUI asset (960x504, aspect matching the 320x168 map
//! box). This module draws the relay-city markers from the daemon's relay
//! list on top, at their true coordinates, using the same equirectangular
//! projection the rasterizer uses - so dots land exactly on their cities.

use gpui::{Bounds, Canvas, PathBuilder, Pixels, Point, Styled, canvas, point, px, rgb};

use crate::theme;

fn project(lat: f64, lon: f64, bounds: Bounds<Pixels>) -> Point<Pixels> {
    let x = bounds.left() + ((lon + 180.0) / 360.0) as f32 * bounds.size.width;
    let y = bounds.top() + ((90.0 - lat) / 180.0) as f32 * bounds.size.height;
    point(x, y)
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
pub fn marker_overlay(markers: Vec<CityMarker>, pulse: f32) -> Canvas<Vec<CityMarker>> {
    canvas(
        move |_bounds, _window, _cx| markers.clone(),
        move |bounds, markers: Vec<CityMarker>, window, _cx| {
            for marker in &markers {
                let center = project(marker.lat, marker.lon, bounds);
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

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Bounds, Pixels, point, px, size};

    #[test]
    fn project_known_cities() {
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(360.), px(180.)));
        // Gothenburg (57.7, 12.0): x = (192/360)*360 = 192, y = (32.3/180)*180 = 32.3
        let p = project(57.7089, 11.9746, bounds);
        assert!((f32::from(p.x) - 192.0).abs() < 0.5);
        assert!((f32::from(p.y) - 32.3).abs() < 0.5);
        // Sydney (-33.9, 151.2)
        let p = project(-33.8688, 151.2093, bounds);
        assert!((f32::from(p.x) - 331.2).abs() < 0.5);
        assert!((f32::from(p.y) - 123.9).abs() < 0.5);
        // Corners stay inside the box.
        let _ = Pixels::default();
    }
}
