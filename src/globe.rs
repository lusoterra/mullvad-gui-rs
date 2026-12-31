//! 3D globe map (software rasterized, like the official Android/desktop
//! globes but rendered on the CPU into a GPUI `RenderImage`).
//!
//! The official clients draw the sphere with WebGL/OpenGL from Mullvad's
//! unit-sphere land triangles. GPUI 0.3 exposes no raw GL pass, and painting
//! ~100k triangles as paths per frame pegged the CPU, so we take the
//! texture-mapping route instead: for every pixel inside the globe disc we
//! cast a ray from the perspective camera, intersect it with the unit
//! sphere, and sample the build-time equirectangular land texture
//! (`images/world.png`, see `build.rs`) at that point. Markers and hop arcs
//! are forward-projected through the exact same camera and drawn as a cheap
//! GPUI canvas overlay on top, so clicks/drags invert through the same math.
//!
//! Rendered frames are cached by the caller (`app.rs`) and only recomputed
//! when the camera moves, so an idle globe costs nothing.

use std::sync::{Arc, OnceLock};

use gpui::{
    Bounds, Canvas, PathBuilder, Pixels, Point, RenderImage, Styled, WeakEntity, canvas, point,
    px, rgb,
};
use image::{Frame, ImageBuffer, Rgba};

use crate::app::MullvadApp;
use crate::map::{CityMarker, MarkerKind};
use crate::theme;

// ---------------------------------------------------------------------------
// Small vec3 math

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub fn dot(self, o: Vec3) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn add(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    pub fn sub(self, o: Vec3) -> Vec3 {
        Vec3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    pub fn scale(self, s: f32) -> Vec3 {
        Vec3::new(self.x * s, self.y * s, self.z * s)
    }
    pub fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub fn normalized(self) -> Vec3 {
        let l = self.len();
        if l > 1e-12 {
            self.scale(1.0 / l)
        } else {
            self
        }
    }
}

/// lat/lon (degrees) -> unit vector, matching the convention used by
/// `build.rs` for the land triangles and by the official renderers:
/// `(cos(lat)*sin(lon), sin(lat), cos(lat)*cos(lon))`.
pub fn lat_lon_to_vec3(lat: f64, lon: f64) -> Vec3 {
    let phi = lat.to_radians() as f32;
    let theta = lon.to_radians() as f32;
    Vec3::new(phi.cos() * theta.sin(), phi.sin(), phi.cos() * theta.cos())
}

/// Unit (or any) vector -> (lat, lon) degrees, inverse of `lat_lon_to_vec3`.
pub fn vec3_to_lat_lon(v: Vec3) -> (f64, f64) {
    let n = v.normalized();
    let lat = n.y.clamp(-1.0, 1.0).asin().to_degrees() as f64;
    let lon = n.x.atan2(n.z).to_degrees() as f64;
    (lat, lon)
}

// ---------------------------------------------------------------------------
// Camera

/// Matches the official clients (`angleOfView = 70` in desktop 3dmap.ts,
/// `FIELD_OF_VIEW = 70` on Android).
pub const FOV_DEGREES: f32 = 70.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlobeCamera {
    pub center_lat: f64,
    pub center_lon: f64,
    /// Distance from the sphere center; 1.0 would touch the surface.
    pub dist: f32,
}

impl GlobeCamera {
    /// Orthonormal view basis + focal length for a viewport of `bounds`.
    /// The projection center sits at (`width/2`, `height * center_y_frac`)
    /// so the globe rides above the connection panel, like the 2D map.
    fn basis(
        &self,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> (Vec3, Vec3, Vec3, Vec3, f32, Point<Pixels>) {
        let center = lat_lon_to_vec3(self.center_lat, self.center_lon);
        let cam_pos = center.scale(self.dist);
        let fwd = center.scale(-1.0);
        let right = fwd.cross(Vec3::new(0.0, 1.0, 0.0)).normalized();
        let focal = (f32::from(bounds.size.height) / 2.0) / (FOV_DEGREES.to_radians() / 2.0).tan();
        let pp = point(
            bounds.left() + bounds.size.width / 2.0,
            bounds.top() + bounds.size.height * center_y_frac,
        );
        (center, cam_pos, fwd, right, focal, pp)
    }

    /// a point is on the visible cap iff `dot(p_unit, center) > 1/dist`
    /// (tangent geometry for a unit sphere viewed from `dist`).
    fn visible(&self, center: Vec3, p_unit: Vec3) -> bool {
        center.dot(p_unit) > 1.0 / self.dist
    }

    /// Forward-project a world point (unit or lifted, e.g. arc points).
    /// Returns `None` when the point is on the far side of the globe.
    pub fn project(
        &self,
        p: Vec3,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> Option<Point<Pixels>> {
        let (center, cam_pos, fwd, right, focal, pp) = self.basis(bounds, center_y_frac);
        if !self.visible(center, p.normalized()) {
            return None;
        }
        let up = right.cross(fwd);
        let rel = p.sub(cam_pos);
        let z = rel.dot(fwd);
        if z <= 0.05 {
            return None;
        }
        let x = rel.dot(right);
        let y = rel.dot(up);
        Some(point(
            pp.x + px(focal * x / z),
            pp.y - px(focal * y / z),
        ))
    }

    /// Convenience: project a lat/lon surface point.
    pub fn project_lat_lon(
        &self,
        lat: f64,
        lon: f64,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> Option<Point<Pixels>> {
        self.project(lat_lon_to_vec3(lat, lon), bounds, center_y_frac)
    }

    /// Inverse projection: screen pixel -> unit vector of the surface
    /// point under the cursor, or `None` when the ray misses the disc.
    pub fn unproject_vec3(
        &self,
        pos: Point<Pixels>,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> Option<Vec3> {
        let (_center, cam_pos, fwd, right, focal, pp) = self.basis(bounds, center_y_frac);
        let up = right.cross(fwd);
        let nx = f32::from(pos.x - pp.x) / focal;
        let ny = -f32::from(pos.y - pp.y) / focal;
        let dir = fwd.add(right.scale(nx)).add(up.scale(ny)).normalized();
        let b = cam_pos.dot(dir);
        let c = cam_pos.dot(cam_pos) - 1.0;
        let disc = b * b - c;
        if disc < 0.0 {
            return None;
        }
        let t = -b - disc.sqrt();
        if t <= 0.0 {
            return None;
        }
        Some(cam_pos.add(dir.scale(t)).normalized())
    }

    /// Inverse projection: screen pixel -> lat/lon on the sphere surface.
    /// Used for wheel-zoom anchoring; clicks forward-project cities instead.
    pub fn unproject(
        &self,
        pos: Point<Pixels>,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> Option<(f64, f64)> {
        self.unproject_vec3(pos, bounds, center_y_frac)
            .map(vec3_to_lat_lon)
    }
}

/// Rotate `v` around `axis` (unit) by `angle` radians (Rodrigues' formula).
pub fn rotate_around_axis(v: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v.scale(c)
        .add(axis.cross(v).scale(s))
        .add(axis.scale(axis.dot(v) * (1.0 - c)))
}

/// Trackball drag step: rotate `center` (unit vector) by the shortest-arc
/// rotation taking surface point `prev` to `now` (both unit vectors in
/// world space, invariant under camera moves). Stable at high latitudes,
/// unlike lat/lon-delta dragging where longitude swings wildly near the
/// poles. Returns the new center unit vector.
pub fn drag_rotate(center: Vec3, prev: Vec3, now: Vec3) -> Vec3 {
    let axis = prev.cross(now);
    let sin_t = axis.len();
    let cos_t = prev.dot(now).clamp(-1.0, 1.0);
    if sin_t < 1e-6 || cos_t > 0.99999 {
        return center;
    }
    rotate_around_axis(center, axis.scale(1.0 / sin_t), cos_t.acos())
}

/// Full trackball step for a drag event: rotate `center` so the grabbed
/// surface point `prev` ends up under `cursor`, given that `now` was the
/// surface point under the cursor before the move. A single shortest-arc
/// rotation of the center leaves a roll residual (the camera's up-vector
/// is re-derived from lat/lon), so iterate: measure the point actually
/// under the cursor under the candidate camera and correct toward `prev`.
/// Converges in 2-3 iterations even for large single-event jumps.
pub fn track_center(
    center0: Vec3,
    dist: f32,
    bounds: Bounds<Pixels>,
    center_y_frac: f32,
    cursor: Point<Pixels>,
    prev: Vec3,
    now: Vec3,
) -> Vec3 {
    // Rotating the camera by R moves a fixed point p to the screen
    // position previously showing R^-1 p, so to bring `prev` under the
    // cursor (currently showing `u`) we rotate by arc(u -> prev).
    let mut center = center0;
    let mut u = now;
    for _ in 0..4 {
        center = drag_rotate(center, u, prev);
        let (lat, lon) = vec3_to_lat_lon(center);
        let cam = GlobeCamera {
            center_lat: lat,
            center_lon: lon,
            dist,
        };
        let Some(measured) = cam.unproject_vec3(cursor, bounds, center_y_frac) else {
            break;
        };
        u = measured;
        if u.dot(prev) > 0.9999 {
            break;
        }
    }
    center
}

/// Map the shared 2D-map zoom (1.0 = whole world width) to a globe camera
/// distance. Zoom 1 -> 2.6 (whole globe fits, like the Android default),
/// zoom 5 (the connect flight target) -> ~1.6, clamped to [1.15, 5.0].
pub fn dist_for_zoom(map_zoom: f64) -> f32 {
    (2.6 * map_zoom.powf(-0.30)).clamp(1.15, 5.0) as f32
}

// ---------------------------------------------------------------------------
// Land texture (build-time equirectangular raster; see build.rs)

struct LandTexture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

fn land_texture() -> &'static LandTexture {
    static TEX: OnceLock<LandTexture> = OnceLock::new();
    TEX.get_or_init(|| {
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/world.png"));
        let img = image::load_from_memory(bytes)
            .expect("decode world.png")
            .to_rgba8();
        let (w, h) = (img.width(), img.height());
        LandTexture {
            w,
            h,
            rgba: img.into_raw(),
        }
    })
}

/// Bilinear sample of the land texture at fractional texel coords.
/// Returns (r, g, b, a) with a=255 on land, 0 on ocean (edge-AA between).
fn sample_land(tex: &LandTexture, u: f32, v: f32) -> (f32, f32, f32, f32) {
    let tw = tex.w as f32;
    let th = tex.h as f32;
    // Wrap in u (antimeridian), clamp in v (poles).
    let x = u.rem_euclid(tw);
    let y = v.clamp(0.0, th - 1.0);
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1) % tex.w;
    let y1 = (y0 + 1).min(tex.h - 1);
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;
    let px = |xx: u32, yy: u32| -> [f32; 4] {
        let i = ((yy * tex.w + xx) * 4) as usize;
        [
            tex.rgba[i] as f32,
            tex.rgba[i + 1] as f32,
            tex.rgba[i + 2] as f32,
            tex.rgba[i + 3] as f32,
        ]
    };
    let c00 = px(x0, y0);
    let c10 = px(x1, y0);
    let c01 = px(x0, y1);
    let c11 = px(x1, y1);
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        let top = c00[i] * (1.0 - fx) + c10[i] * fx;
        let bot = c01[i] * (1.0 - fx) + c11[i] * fx;
        out[i] = top * (1.0 - fy) + bot * fy;
    }
    (out[0], out[1], out[2], out[3])
}

// Official desktop globe colors (3dmap.ts):
// land [0.16, 0.302, 0.45] = #294D73, ocean [0.098, 0.18, 0.271] = #192E45,
// space [10, 25, 35] = #0A1923 (theme::SPACE).
const OCEAN: (f32, f32, f32) = (25.0, 46.0, 69.0);

/// Rasterize one globe frame into a BGRA byte buffer (GPUI's RenderImage
/// convention is BGRA - see the RGBA->BGRA conversion in gpui's image
/// decoder). `width`/`height` are device pixels; the returned buffer is
/// ready for `render_image()`.
pub fn render_globe(
    width: u32,
    height: u32,
    camera: GlobeCamera,
    center_y_frac: f32,
) -> Vec<u8> {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let bounds = Bounds::new(point(px(0.), px(0.)), gpui::size(px(w), px(h)));
    let (center, cam_pos, fwd, right, focal, pp) = camera.basis(bounds, center_y_frac);
    let up = right.cross(fwd);
    let tex = land_texture();

    // Space background everywhere; the disc overwrites its bounding box.
    let mut buf = vec![0u8; (width * height * 4) as usize];
    for px4 in buf.chunks_exact_mut(4) {
        px4.copy_from_slice(&[35, 25, 10, 255]); // SPACE #0A1923 in BGRA
    }

    // Disc screen radius: r_px = focal / sqrt(dist^2 - 1).
    let disc_r = focal / (camera.dist * camera.dist - 1.0).sqrt();
    let x_lo = ((f32::from(pp.x) - disc_r).floor().max(0.0)) as i32;
    let x_hi = ((f32::from(pp.x) + disc_r).ceil().min(w - 1.0)) as i32;
    let y_lo = ((f32::from(pp.y) - disc_r).floor().max(0.0)) as i32;
    let y_hi = ((f32::from(pp.y) + disc_r).ceil().min(h - 1.0)) as i32;
    if x_hi < x_lo || y_hi < y_lo {
        return buf;
    }

    // Camera-fixed key light (from above-behind the viewer), matching the
    // flat official look with just enough shading to read as a sphere.
    let light = center
        .add(up.scale(0.45))
        .sub(right.scale(0.30))
        .normalized();

    let step = 1.0 / focal;
    let cc = cam_pos.dot(cam_pos) - 1.0;
    for py in y_lo..=y_hi {
        let ny = -(py as f32 + 0.5 - f32::from(pp.y)) / focal;
        let row_dir = fwd.add(up.scale(ny));
        let mut dir = row_dir.add(right.scale(-f32::from(pp.x) / focal + (x_lo as f32 + 0.5) * step));
        for px_x in x_lo..=x_hi {
            // Ray-sphere intersection (unnormalized dir is fine here).
            let a = dir.dot(dir);
            let b = cam_pos.dot(dir);
            let disc = b * b - a * cc;
            if disc >= 0.0 {
                let t = (-b - disc.sqrt()) / a;
                if t > 0.0 {
                    let p = cam_pos.add(dir.scale(t)); // unit sphere point
                    let lat = p.y.clamp(-1.0, 1.0).asin().to_degrees();
                    let lon = p.x.atan2(p.z).to_degrees();
                    let u = (lon + 180.0) / 360.0 * tex.w as f32 - 0.5;
                    let v = (90.0 - lat) / 180.0 * tex.h as f32 - 0.5;
                    let (lr, lg, lb, la) = sample_land(tex, u, v);
                    // Smoothstep the land alpha so coasts stay crisp
                    // instead of bilinearly smeared.
                    let lf = la / 255.0;
                    let land_frac = lf * lf * (3.0 - 2.0 * lf);
                    let diffuse = p.dot(light).clamp(0.0, 1.0);
                    let shade = 0.80 + 0.20 * diffuse;
                    let r = (OCEAN.0 * (1.0 - land_frac) + lr * land_frac) * shade;
                    let g = (OCEAN.1 * (1.0 - land_frac) + lg * land_frac) * shade;
                    let bl = (OCEAN.2 * (1.0 - land_frac) + lb * land_frac) * shade;
                    let i = ((py as u32 * width + px_x as u32) * 4) as usize;
                    buf[i] = bl.clamp(0.0, 255.0) as u8;
                    buf[i + 1] = g.clamp(0.0, 255.0) as u8;
                    buf[i + 2] = r.clamp(0.0, 255.0) as u8;
                    buf[i + 3] = 255;
                }
            }
            dir = dir.add(right.scale(step));
        }
    }
    buf
}

/// Wrap a BGRA frame in a GPUI `RenderImage`.
pub fn render_image(width: u32, height: u32, bgra: Vec<u8>) -> Arc<RenderImage> {
    let buffer: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(width, height, bgra).expect("globe frame size mismatch");
    Arc::new(RenderImage::new(vec![Frame::new(buffer)]))
}

// ---------------------------------------------------------------------------
// Hop arcs (mirrors Android HopArc.kt)

/// Lifted arc between two surface points: `normalize(lerp) * (1 + h*t*(1-t))`
/// with `h = clamp(0.1 * chord, 0.04, 0.40)`, 48 segments.
pub fn arc_points(from: (f64, f64), to: (f64, f64), segments: usize) -> Vec<Vec3> {
    let a = lat_lon_to_vec3(from.0, from.1);
    let b = lat_lon_to_vec3(to.0, to.1);
    let chord = b.sub(a);
    let max_h = (0.1 * chord.len()).clamp(0.04, 0.40);
    let base = 1.0001;
    (0..=segments)
        .map(|i| {
            let t = i as f32 / segments as f32;
            let p = a.add(chord.scale(t)).normalized();
            p.scale(base + max_h * t * (1.0 - t))
        })
        .collect()
}

/// Angular (chord) distance filter mirroring Android's `MIN_HOP_DISTANCE`
/// (20 "sep" units there; here a plain chord threshold so arcs between
/// near-identical points don't render as dots).
pub fn hop_visible(a: (f64, f64), b: (f64, f64)) -> bool {
    lat_lon_to_vec3(a.0, a.1)
        .sub(lat_lon_to_vec3(b.0, b.1))
        .len()
        > 0.02
}

// ---------------------------------------------------------------------------
// Canvas overlay: markers + hop arcs, forward-projected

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

type GlobeOverlayState = (
    Vec<CityMarker>,
    Vec<((f64, f64), (f64, f64))>,
    f32,
    GlobeCamera,
    f32,
);

pub fn globe_overlay(
    markers: Vec<CityMarker>,
    hops: Vec<((f64, f64), (f64, f64))>,
    pulse: f32,
    camera: GlobeCamera,
    center_y_frac: f32,
    bounds_out: Option<WeakEntity<MullvadApp>>,
) -> Canvas<GlobeOverlayState> {
    canvas(
        move |bounds, _window, cx| {
            if let Some(weak) = &bounds_out {
                let _ = weak.update(cx, |this, _| {
                    this.map_bounds = Some(bounds);
                });
            }
            (markers.clone(), hops.clone(), pulse, camera, center_y_frac)
        },
        move |bounds,
              (markers, hops, pulse, camera, center_y_frac): GlobeOverlayState,
              window,
              _cx| {
            // Hop arcs first (under the markers), split into visible runs.
            for (from, to) in &hops {
                let pts = arc_points(*from, *to, 48);
                let mut run: Vec<Point<Pixels>> = Vec::new();
                let mut flush = |run: &mut Vec<Point<Pixels>>| {
                    if run.len() >= 2 {
                        let mut b = PathBuilder::stroke(px(2.));
                        b.move_to(run[0]);
                        for p in &run[1..] {
                            b.line_to(*p);
                        }
                        if let Ok(path) = b.build() {
                            let mut col: gpui::Hsla = rgb(theme::WHITE).into();
                            col.a = 0.65;
                            window.paint_path(path, col);
                        }
                    }
                    run.clear();
                };
                for p in &pts {
                    match camera.project(*p, bounds, center_y_frac) {
                        Some(sp) => run.push(sp),
                        None => flush(&mut run),
                    }
                }
                flush(&mut run);
            }

            for marker in &markers {
                let Some(center) =
                    camera.project_lat_lon(marker.lat, marker.lon, bounds, center_y_frac)
                else {
                    continue;
                };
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
    use gpui::{Bounds, point, px, size};

    fn bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(0.), px(0.)), size(px(320.), px(400.)))
    }

    #[test]
    fn lat_lon_roundtrip() {
        for (lat, lon) in [
            (0.0, 0.0),
            (57.7089, 11.9746),
            (-33.8688, 151.2093),
            (80.0, -179.0),
            (-75.0, 179.5),
            (35.7, -122.4),
        ] {
            let (la, lo) = vec3_to_lat_lon(lat_lon_to_vec3(lat, lon));
            assert!((la - lat).abs() < 1e-3, "{lat} -> {la}");
            let d = (lo - lon).abs() % 360.0;
            let d = d.min(360.0 - d);
            assert!(d < 1e-3, "{lon} -> {lo}");
        }
    }

    #[test]
    fn center_projects_to_principal_point() {
        let cam = GlobeCamera {
            center_lat: 57.7089,
            center_lon: 11.9746,
            dist: 2.0,
        };
        let p = cam
            .project_lat_lon(57.7089, 11.9746, bounds(), 0.30)
            .expect("center must be visible");
        assert!((f32::from(p.x) - 160.0).abs() < 0.6, "x={}", f32::from(p.x));
        assert!((f32::from(p.y) - 120.0).abs() < 0.6, "y={}", f32::from(p.y));
    }

    #[test]
    fn project_unproject_roundtrip() {
        let cam = GlobeCamera {
            center_lat: 20.0,
            center_lon: 10.0,
            dist: 2.2,
        };
        for (lat, lon) in [(57.7, 12.0), (0.0, -20.0), (-30.0, 40.0), (45.0, 10.0)] {
            let p = cam
                .project_lat_lon(lat, lon, bounds(), 0.30)
                .expect("point should be on the visible cap");
            let (la, lo) = cam
                .unproject(p, bounds(), 0.30)
                .expect("projection must invert");
            assert!((la - lat).abs() < 0.15, "{lat} -> {la}");
            assert!((lo - lon).abs() < 0.15, "{lon} -> {lo}");
        }
    }

    #[test]
    fn backside_is_hidden_and_unproject_misses() {
        let cam = GlobeCamera {
            center_lat: 0.0,
            center_lon: 0.0,
            dist: 2.0,
        };
        assert!(cam.project_lat_lon(0.0, 180.0, bounds(), 0.5).is_none());
        assert!(cam.project_lat_lon(0.0, -170.0, bounds(), 0.5).is_none());
        // Corner pixel ray misses the disc entirely.
        assert!(cam.unproject(point(px(2.), px(2.)), bounds(), 0.5).is_none());
    }

    #[test]
    fn drag_rotate_tracks_cursor_at_high_latitude() {
        // Simulate a drag at 56N: press at pixel A, move to pixel B.
        // After rotating the center, the grabbed point (prev) must land
        // under the cursor (pixel B) - and stay sane (no longitude whip).
        let cam = GlobeCamera {
            center_lat: 56.0,
            center_lon: 18.0,
            dist: 2.6,
        };
        let b = bounds();
        let pa = point(px(158.), px(164.));
        let pb = point(px(118.), px(149.));
        let prev = cam.unproject_vec3(pa, b, 0.30).expect("press on disc");
        let now = cam.unproject_vec3(pb, b, 0.30).expect("cursor on disc");
        let center = lat_lon_to_vec3(cam.center_lat, cam.center_lon);
        let new_center = track_center(center, cam.dist, b, 0.30, pb, prev, now);
        let (nlat, nlon) = vec3_to_lat_lon(new_center);
        let cam2 = GlobeCamera {
            center_lat: nlat,
            center_lon: nlon,
            dist: cam.dist,
        };
        let under_cursor = cam2
            .unproject_vec3(pb, b, 0.30)
            .expect("cursor still on disc");
        let (glat, glon) = vec3_to_lat_lon(prev);
        let (ulat, ulon) = vec3_to_lat_lon(under_cursor);
        assert!((ulat - glat).abs() < 1.0, "lat {glat} -> {ulat}");
        let d = (ulon - glon).abs() % 360.0;
        let d = d.min(360.0 - d);
        assert!(d < 1.0, "lon {glon} -> {ulon}");
        // And the center must not have whipsawed across the map.
        assert!((nlon - 18.0).abs() < 30.0, "center lon {nlon}");
        assert!((nlat - 56.0).abs() < 30.0, "center lat {nlat}");
    }

    #[test]
    fn arc_is_lifted_in_the_middle() {
        let pts = arc_points((57.7, 12.0), (55.7, 12.6), 48);
        assert_eq!(pts.len(), 49);
        assert!(pts[0].len() > 1.0 && pts[0].len() < 1.001);
        assert!(pts[48].len() > 1.0 && pts[48].len() < 1.001);
        assert!(pts[24].len() > pts[0].len(), "midpoint must be lifted");
        let long = arc_points((57.7, 12.0), (-33.9, 151.2), 48);
        assert!(long[24].len() > 1.03, "long haul lifts more: {}", long[24].len());
        assert!(!hop_visible((57.7, 12.0), (57.75, 12.05)));
        assert!(hop_visible((57.7, 12.0), (55.7, 12.6)));
    }

    #[test]
    fn dist_for_zoom_mapping() {
        assert!((dist_for_zoom(1.0) - 2.6).abs() < 0.01);
        assert!(dist_for_zoom(5.0) < dist_for_zoom(1.0));
        assert!(dist_for_zoom(5.0) > 1.5 && dist_for_zoom(5.0) < 1.8);
        assert!((dist_for_zoom(100.0) - 1.15).abs() < 0.01);
        assert!((dist_for_zoom(0.01) - 5.0).abs() < 0.01);
    }

    #[test]
    fn renders_land_ocean_and_space() {
        let cam = GlobeCamera {
            center_lat: 57.7089,
            center_lon: 11.9746,
            dist: 2.6,
        };
        let buf = render_globe(160, 200, cam, 0.30);
        let at = |x: usize, y: usize| -> (u8, u8, u8, u8) {
            let i = (y * 160 + x) * 4;
            (buf[i + 2], buf[i + 1], buf[i], buf[i + 3]) // BGRA -> RGBA
        };
        // Center of the disc (principal point at 30% height): Gothenburg,
        // land-colored (shaded #294D73).
        let (r, g, b, a) = at(80, 60);
        assert_eq!(a, 255);
        assert!(r > 28 && r < 44 && g > 58 && g < 80 && b > 88 && b < 118, "land {r},{g},{b}");
        // Corner: space background #0A1923.
        assert_eq!(at(2, 2), (10, 25, 35, 255));
        // Facing the mid-Pacific: ocean color #192E45 (shaded).
        let pac = GlobeCamera {
            center_lat: 0.0,
            center_lon: -155.0,
            dist: 2.6,
        };
        let buf = render_globe(160, 200, pac, 0.30);
        let i = (60 * 160 + 80) * 4;
        let (r, g, b) = (buf[i + 2], buf[i + 1], buf[i]);
        assert!(b > g && g > r && r > 12, "ocean {r},{g},{b}");
        assert!(r < 32 && g < 52 && b < 76, "ocean not land {r},{g},{b}");
    }

    /// Manual preview: `GLOBE_PREVIEW=/tmp/globe.png cargo test render_preview`
    #[test]
    fn render_preview() {
        let Ok(path) = std::env::var("GLOBE_PREVIEW") else {
            return;
        };
        let cam = GlobeCamera {
            center_lat: 35.0,
            center_lon: 20.0,
            dist: 2.6,
        };
        let (w, h) = (640u32, 800u32);
        let mut bgra = render_globe(w, h, cam, 0.30);
        for px4 in bgra.chunks_exact_mut(4) {
            px4.swap(0, 2);
        }
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> = ImageBuffer::from_raw(w, h, bgra).unwrap();
        img.save(&path).expect("save preview");
        eprintln!("wrote {path}");
    }
}
