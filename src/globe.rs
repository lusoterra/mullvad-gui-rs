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
use crate::map::CityMarker;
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

/// A camera's view basis computed once for a viewport. The overlay
/// projects tens of thousands of border/coastline points per frame;
/// recomputing the basis per point dominated the frame cost.
pub struct GlobeProjector {
    center: Vec3,
    cam_pos: Vec3,
    fwd: Vec3,
    right: Vec3,
    up: Vec3,
    focal: f32,
    pp: Point<Pixels>,
    /// `dot(p_unit, center) > inv_dist` is the visible-cap test.
    inv_dist: f32,
}

impl GlobeProjector {
    pub fn new(camera: &GlobeCamera, bounds: Bounds<Pixels>, center_y_frac: f32) -> Self {
        let (center, cam_pos, fwd, right, focal, pp) = camera.basis(bounds, center_y_frac);
        let up = right.cross(fwd);
        Self {
            center,
            cam_pos,
            fwd,
            right,
            up,
            focal,
            pp,
            inv_dist: 1.0 / camera.dist,
        }
    }

    /// a point is on the visible cap iff `dot(p_unit, center) > 1/dist`
    /// (tangent geometry for a unit sphere viewed from `dist`).
    #[inline]
    pub fn visible(&self, p_unit: Vec3) -> bool {
        self.center.dot(p_unit) > self.inv_dist
    }

    /// Forward-project a world point (unit or lifted, e.g. arc points).
    /// Returns `None` when the point is on the far side of the globe.
    #[inline]
    pub fn project(&self, p: Vec3) -> Option<Point<Pixels>> {
        if !self.visible(p.normalized()) {
            return None;
        }
        let rel = p.sub(self.cam_pos);
        let z = rel.dot(self.fwd);
        if z <= 0.05 {
            return None;
        }
        let x = rel.dot(self.right);
        let y = rel.dot(self.up);
        Some(point(
            self.pp.x + px(self.focal * x / z),
            self.pp.y - px(self.focal * y / z),
        ))
    }

    /// Convenience: project a lat/lon surface point.
    #[inline]
    pub fn project_lat_lon(&self, lat: f64, lon: f64) -> Option<Point<Pixels>> {
        self.project(lat_lon_to_vec3(lat, lon))
    }

    /// Opacity factor for a point near the horizon (limb): 1 in the
    /// middle of the disc, fading to 0 at the visible-cap edge so
    /// borders/coastlines/arcs dissolve into the sphere instead of
    /// ending as a hard cut. `p_unit` need not be normalized.
    pub fn limb_fade(&self, p_unit: Vec3) -> f32 {
        // cos angular distance from view center; horizon at inv_dist.
        let c = self.center.dot(p_unit.normalized());
        let t = (c - self.inv_dist) / (1.0 - self.inv_dist).max(1e-4);
        t.clamp(0.0, 1.0).powf(0.6)
    }
}

impl GlobeCamera {
    /// Orthonormal view basis + focal length for a viewport of `bounds`.
    /// The projection center sits at (`width/2`, `height * center_y_frac`)
    /// so the globe rides above the connection panel.
    fn basis(
        &self,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> (Vec3, Vec3, Vec3, Vec3, f32, Point<Pixels>) {
        let center = lat_lon_to_vec3(self.center_lat, self.center_lon);
        let cam_pos = center.scale(self.dist);
        let fwd = center.scale(-1.0);
        let right = fwd.cross(Vec3::new(0.0, 1.0, 0.0)).normalized();
        let focal =
            (f32::from(bounds.size.height) / 2.0) / (FOV_DEGREES.to_radians() / 2.0).tan();
        let pp = point(
            bounds.left() + bounds.size.width / 2.0,
            bounds.top() + bounds.size.height * center_y_frac,
        );
        (center, cam_pos, fwd, right, focal, pp)
    }

    /// Forward-project a world point (unit or lifted, e.g. arc points).
    /// Returns `None` when the point is on the far side of the globe.
    pub fn project(
        &self,
        p: Vec3,
        bounds: Bounds<Pixels>,
        center_y_frac: f32,
    ) -> Option<Point<Pixels>> {
        GlobeProjector::new(self, bounds, center_y_frac).project(p)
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

/// Focal length in pixels for a viewport height (matches `basis()`).
pub fn focal_px(viewport_height: Pixels) -> f32 {
    (f32::from(viewport_height) / 2.0) / (FOV_DEGREES.to_radians() / 2.0).tan()
}

/// Pan step for a drag delta: yaw the camera center around the world
/// Y axis, then pitch around its (recomputed) east axis, so north stays
/// up and the globe follows the cursor like a flat map pan. The rad/px
/// scale is derived from the perspective at the disc center:
/// a center rotation of θ moves a fixed point by `focal*θ/(dist-1)` px,
/// so θ = Δpx*(dist-1)/focal. Works even when the cursor leaves the
/// disc (pure pixel deltas), unlike ray-based tracking.
pub fn pan_center(center: Vec3, dx_px: f32, dy_px: f32, focal: f32, dist: f32) -> Vec3 {
    // Screen derivative at the disc center: Δpx ≈ focal*θ/(dist-1) for
    // pitch, and focal*cos(lat)*θ/(dist-1) for yaw (longitude degrees
    // shrink toward the poles). Clamp cos(lat) so polar pans stay sane.
    let k_pitch = (dist - 1.0).max(0.05) / focal;
    let cos_lat = center.y.clamp(-1.0, 1.0).asin().cos().max(0.25);
    let k_yaw = k_pitch / cos_lat;
    // Ry(+θ) increases longitude; cursor right (dx>0) must move the
    // surface right, i.e. center longitude decreases.
    let c1 = rotate_around_axis(center, Vec3::new(0.0, 1.0, 0.0), -dx_px * k_yaw);
    let right = c1.scale(-1.0).cross(Vec3::new(0.0, 1.0, 0.0)).normalized();
    rotate_around_axis(c1, right, -dy_px * k_pitch)
}

/// Map the shared 2D-map zoom (1.0 = whole world width) to a globe camera
/// distance. Zoom 1 -> 2.6 (whole globe fits, like the Android default),
/// zoom 5 (the connect flight target) -> ~1.6. The zoom range itself is
/// clamped to [1, 14] everywhere (wheel, damping, flights), so distance
/// stays in [~1.18, 2.6] and the globe never shrinks past the full-disc
/// view no matter how far out you scroll.
pub fn dist_for_zoom(map_zoom: f64) -> f32 {
    (2.6 * map_zoom.clamp(1.0, 14.0).powf(-0.30)).clamp(1.15, 2.6) as f32
}

// ---------------------------------------------------------------------------
// Land texture (build-time equirectangular raster; see build.rs)

struct LandTexture {
    w: u32,
    h: u32,
    rgba: Vec<u8>,
}

/// Decode the land texture and parse the coastline/border strips (plus
/// their visibility caps) on a background thread at startup, so the
/// first frame does not stall the UI thread on PNG decoding and strip
/// parsing.
pub fn warmup() {
    let _ = land_texture();
    let _ = crate::map::coastlines();
    let _ = crate::map::country_borders();
    let _ = coast_caps();
    let _ = border_caps();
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

    #[derive(Clone, Copy)]
    struct Band {
        x_lo: i32,
        x_hi: i32,
        row_stride: usize,
        cam_pos: Vec3,
        fwd: Vec3,
        right: Vec3,
        up: Vec3,
        focal: f32,
        pp: Point<Pixels>,
        disc_r: f32,
        light: Vec3,
    }

    let band = Band {
        x_lo,
        x_hi,
        row_stride: width as usize * 4,
        cam_pos,
        fwd,
        right,
        up,
        focal,
        pp,
        disc_r,
        light,
    };
    let cc = cam_pos.dot(cam_pos) - 1.0;
    let step_vec = right.scale(1.0 / focal);
    let render_band = move |out: &mut [u8], first_py: i32, tex: &LandTexture| {
        let tw = tex.w as i32;
        let th = tex.h as i32;
        for (row, chunk) in out.chunks_exact_mut(band.row_stride).enumerate() {
            let py = first_py + row as i32;
            let dy = py as f32 + 0.5 - f32::from(band.pp.y);
            // Only the part of the row inside the disc circle can hit.
            let dx_max = (band.disc_r * band.disc_r - dy * dy).max(0.0).sqrt();
            let xs = (((f32::from(band.pp.x) - dx_max).ceil() as i32).max(band.x_lo))
                .min(band.x_hi + 1);
            let xe = (((f32::from(band.pp.x) + dx_max).floor() as i32).min(band.x_hi))
                .max(band.x_lo - 1);
            if xe < xs {
                continue;
            }
            let ny = -dy / band.focal;
            let mut dir = band
                .fwd
                .add(band.up.scale(ny))
                .add(band.right.scale((xs as f32 + 0.5 - f32::from(band.pp.x)) / band.focal));
            for px_x in xs..=xe {
                let a = dir.dot(dir);
                let b = band.cam_pos.dot(dir);
                let disc = b * b - a * cc;
                if disc >= 0.0 {
                    let t = (-b - disc.sqrt()) / a;
                    if t > 0.0 {
                        let p = band.cam_pos.add(dir.scale(t)); // unit sphere point
                        let lat = p.y.clamp(-1.0, 1.0).asin().to_degrees();
                        let lon = p.x.atan2(p.z).to_degrees();
                        // Nearest texel: the texture (2880px) is far
                        // higher-res than the screen disc at normal
                        // zooms, and the vector coast stroke keeps
                        // edges crisp - bilinear sampling cost several
                        // times more per pixel for no visible gain.
                        let mut ix = (((lon + 180.0) / 360.0 * tw as f32).round() as i32) % tw;
                        if ix < 0 {
                            ix += tw;
                        }
                        let iy = (((90.0 - lat) / 180.0 * th as f32).round() as i32)
                            .clamp(0, th - 1);
                        let ti = ((iy * tw + ix) * 4) as usize;
                        let (lr, lg, lb, la) = (
                            tex.rgba[ti] as f32,
                            tex.rgba[ti + 1] as f32,
                            tex.rgba[ti + 2] as f32,
                            tex.rgba[ti + 3] as f32,
                        );
                        let diffuse = p.dot(band.light).clamp(0.0, 1.0);
                        let shade = 0.90 + 0.10 * diffuse;
                        let i = ((px_x as u32) * 4) as usize;
                        if la > 127.0 {
                            chunk[i] = (lb * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 1] = (lg * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 2] = (lr * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 3] = 255;
                        } else {
                            chunk[i] = (OCEAN.2 * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 1] = (OCEAN.1 * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 2] = (OCEAN.0 * shade).clamp(0.0, 255.0) as u8;
                            chunk[i + 3] = 255;
                        }
                    }
                }
                dir = dir.add(step_vec);
            }
        }
    };

    let y0 = y_lo as usize;
    let y1 = (y_hi + 1) as usize;
    let total_px = width as usize * (y1 - y0);
    let n_bands = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(8);
    if n_bands <= 1 || total_px < 60_000 {
        let (head, _) = buf.split_at_mut(y1 * band.row_stride);
        let out = &mut head[y0 * band.row_stride..];
        render_band(out, y_lo, tex);
    } else {
        let band_rows = ((y1 - y0) + n_bands - 1) / n_bands;
        let (head, _) = buf.split_at_mut(y1 * band.row_stride);
        let region = &mut head[y0 * band.row_stride..];
        std::thread::scope(|scope| {
            for (i, chunk) in region.chunks_mut(band_rows * band.row_stride).enumerate() {
                let first_py = y_lo + (i * band_rows) as i32;
                let render_band = &render_band;
                scope.spawn(move || render_band(chunk, first_py, tex));
            }
        });
    }
    buf
}

/// Blur the sub-rectangle (`x`, `y`, `w`, `h`) of a BGRA frame, downsampled
/// 4x and rounded to `radius` (in small-res pixels) - the official panel's
/// `backdrop-filter: blur(6px)`, done in software since we own the raster.
/// Returns (width, height, BGRA) at 1/4 resolution; the caller upscales it
/// back over the exact panel rectangle.
pub fn blur_region_bgra(
    src: &[u8],
    sw: u32,
    sh: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    radius: f32,
) -> Option<(u32, u32, Vec<u8>)> {
    if w < 8 || h < 8 || x + w > sw || y + h > sh || sw == 0 || sh == 0 {
        return None;
    }
    // 1/8 resolution, sampling a 2x2 block per output cell: the result
    // is box-blurred and upscaled anyway, so a full-area average per
    // cell bought nothing but latency (the panel blur visibly lagged
    // the globe while this ran on the UI thread every moving frame).
    let dw = (w / 8).max(2);
    let dh = (h / 8).max(2);
    let mut small = vec![0u8; (dw * dh * 4) as usize];
    for sy in 0..dh {
        let cy = y + (sy * h / dh).min(h - 1);
        for sx in 0..dw {
            let cx = x + (sx * w / dw).min(w - 1);
            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
            let mut n = 0u32;
            for yy in cy..(cy + 2).min(y + h) {
                for xx in cx..(cx + 2).min(x + w) {
                    let i = ((yy * sw + xx) * 4) as usize;
                    b += src[i] as u32;
                    g += src[i + 1] as u32;
                    r += src[i + 2] as u32;
                    n += 1;
                }
            }
            let n = n.max(1);
            let o = ((sy * dw + sx) * 4) as usize;
            small[o] = (b / n) as u8;
            small[o + 1] = (g / n) as u8;
            small[o + 2] = (r / n) as u8;
            small[o + 3] = 255;
        }
    }
    // Separable box blur at the tiny resolution (radius 2, two passes
    // gives a soft Gaussian-ish kernel ~32 full-res px wide).
    let rad = 2i32;
    for _ in 0..2 {
        for horizontal in [true, false] {
            let src_small = std::mem::take(&mut small);
            let mut out = src_small.clone();
            for yy in 0..dh {
                for xx in 0..dw {
                    let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
                    for k in -rad..=rad {
                        let (xs, ys) = if horizontal {
                            (((xx as i32 + k).clamp(0, dw as i32 - 1)) as u32, yy)
                        } else {
                            (xx, ((yy as i32 + k).clamp(0, dh as i32 - 1)) as u32)
                        };
                        let i = ((ys * dw + xs) * 4) as usize;
                        b += src_small[i] as u32;
                        g += src_small[i + 1] as u32;
                        r += src_small[i + 2] as u32;
                        n += 1;
                    }
                    let o = ((yy * dw + xx) * 4) as usize;
                    out[o] = (b / n) as u8;
                    out[o + 1] = (g / n) as u8;
                    out[o + 2] = (r / n) as u8;
                    out[o + 3] = 255;
                }
            }
            small = out;
        }
    }

    // Soft edge falloff: fade alpha out over the outer ~2 small px on
    // every side (and fully at the rounded corners). A hard alpha cut
    // at the sampled rect edge produced the visible "thick border"
    // fringe where the 1/8-res texels met the unblurred globe.
    let rr = radius.round().max(1.0);
    let edge = 2.0f32;
    for sy in 0..dh {
        for sx in 0..dw {
            let fx = sx as f32 + 0.5;
            let fy = sy as f32 + 0.5;
            let ex = fx.min(dw as f32 - fx).min(fx).min(dw as f32 - fx);
            let ey = fy.min(dh as f32 - fy).min(fy).min(dh as f32 - fy);
            let mut a = (ex.min(ey) / edge).clamp(0.0, 1.0);
            // Rounded corners: distance outside the corner circles.
            let near_right = fx > dw as f32 - rr;
            let near_left = fx < rr;
            let near_bottom = fy > dh as f32 - rr;
            let near_top = fy < rr;
            let corner = if near_left && near_top {
                Some((rr, rr))
            } else if near_right && near_top {
                Some((dw as f32 - rr, rr))
            } else if near_left && near_bottom {
                Some((rr, dh as f32 - rr))
            } else if near_right && near_bottom {
                Some((dw as f32 - rr, dh as f32 - rr))
            } else {
                None
            };
            if let Some((cx, cy)) = corner {
                let ddx = fx - cx;
                let ddy = fy - cy;
                let d = (ddx * ddx + ddy * ddy).sqrt();
                a = a.min(((rr - d) / edge + 0.5).clamp(0.0, 1.0));
            }
            let o = ((sy * dw + sx) * 4 + 3) as usize;
            small[o] = (255.0 * a) as u8;
        }
    }
    Some((dw, dh, small))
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
/// with `h = clamp(0.32 * chord, 0.08, 0.75)`. Tall ballistic hops: even
/// city-pair hops a few hundred km apart get a clearly visible arc.
pub fn arc_points(from: (f64, f64), to: (f64, f64), segments: usize) -> Vec<Vec3> {
    let a = lat_lon_to_vec3(from.0, from.1);
    let b = lat_lon_to_vec3(to.0, to.1);
    let chord = b.sub(a);
    let max_h = (0.32 * chord.len()).clamp(0.08, 0.75);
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
// Per-strip visibility caps (computed once, lazily)

/// (mean direction, worst-case angular radius) of a polyline strip: if
/// the mean is farther from the view center than the cap radius plus the
/// horizon, no point of the strip can be visible.
fn strip_cap(strip: &[Vec3]) -> (Vec3, f32) {
    let mut mean = Vec3::new(0.0, 0.0, 0.0);
    for p in strip {
        mean = mean.add(*p);
    }
    let n = strip.len().max(1) as f32;
    let mean = mean.scale(1.0 / n).normalized();
    let mut max_cos = 1.0f32;
    for p in strip {
        let c = mean.dot(p.normalized());
        if c < max_cos {
            max_cos = c;
        }
    }
    // angular radius from the worst cosine, with a hair of margin.
    let max_angle = max_cos.clamp(-1.0, 1.0).acos() + 0.02;
    (mean, max_angle)
}

fn border_caps() -> &'static Vec<(Vec3, f32)> {
    static CAPS: std::sync::OnceLock<Vec<(Vec3, f32)>> = std::sync::OnceLock::new();
    CAPS.get_or_init(|| {
        crate::map::country_borders()
            .iter()
            .map(|s| strip_cap(s))
            .collect()
    })
}

fn coast_caps() -> &'static Vec<(Vec3, f32)> {
    static CAPS: std::sync::OnceLock<Vec<(Vec3, f32)>> = std::sync::OnceLock::new();
    CAPS.get_or_init(|| crate::map::coastlines().iter().map(|s| strip_cap(s)).collect())
}

/// Could any point of a strip (with precomputed `(mean, max_angle)`)
/// be on the visible cap for this projector? The closest possible
/// strip point sits at `angle(mean, center) - max_angle` from the view
/// center; if even that is past the horizon, nothing is visible. The
/// bound is conservative: strips it accepts may still be culled point
/// by point by `project`.
fn strip_maybe_visible(proj: &GlobeProjector, cap: &(Vec3, f32)) -> bool {
    let d = proj.center.dot(cap.0).clamp(-1.0, 1.0);
    let (s_a, c_a) = cap.1.sin_cos();
    d * c_a + (1.0 - d * d).sqrt() * s_a > proj.inv_dist
}

// ---------------------------------------------------------------------------
// Canvas overlay: markers + hop arcs, forward-projected

type GlobeOverlayState = (
    Vec<CityMarker>,
    Vec<((f64, f64), (f64, f64))>,
    f32,
    Option<(f64, f64)>,
    GlobeCamera,
    f32,
);

pub fn globe_overlay(
    markers: Vec<CityMarker>,
    hops: Vec<((f64, f64), (f64, f64))>,
    pulse: f32,
    hover: Option<(f64, f64)>,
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
            (markers.clone(), hops.clone(), pulse, hover, camera, center_y_frac)
        },
        move |bounds,
              (markers, hops, pulse, hover, camera, center_y_frac): GlobeOverlayState,
              window,
              _cx| {
            let proj = GlobeProjector::new(&camera, bounds, center_y_frac);
            // Country borders + vector coastlines (crisp at any zoom),
            // under the arcs/markers. Strips whose bounding cap cannot
            // intersect the visible cap are skipped outright. Interior
            // segments (limb fade >= 0.92) are batched into one path;
            // rim segments are stroked individually with alpha scaled
            // by the limb fade, so lines dissolve into the sphere
            // instead of ending as a hard cut at the horizon.
            for (strips, caps, width, color, alpha) in [
                (
                    crate::map::country_borders(),
                    border_caps(),
                    px(1.1),
                    0x0A1B2Au32,
                    0.8f32,
                ),
                (
                    crate::map::coastlines(),
                    coast_caps(),
                    px(1.6),
                    0x081726u32,
                    0.95f32,
                ),
            ] {
                let mut batch = PathBuilder::stroke(width);
                let mut any = false;
                let mut rim: Vec<(Point<Pixels>, Point<Pixels>, f32)> = Vec::new();
                for (strip, cap) in strips.iter().zip(caps.iter()) {
                    if !strip_maybe_visible(&proj, cap) {
                        continue;
                    }
                    let mut prev: Option<(Point<Pixels>, f32)> = None;
                    let mut last_kept: Option<Point<Pixels>> = None;
                    for p in strip {
                        match proj.project(*p) {
                            Some(sp) => {
                                let far_enough = match last_kept {
                                    None => true,
                                    Some(l) => {
                                        let dx = f32::from(sp.x - l.x);
                                        let dy = f32::from(sp.y - l.y);
                                        dx * dx + dy * dy >= 1.44
                                    }
                                };
                                if !far_enough {
                                    continue;
                                }
                                let f = proj.limb_fade(*p);
                                if let Some((lp, lf)) = prev {
                                    let fm = (lf + f) * 0.5;
                                    if fm >= 0.92 {
                                        batch.move_to(lp);
                                        batch.line_to(sp);
                                        any = true;
                                    } else {
                                        rim.push((lp, sp, fm));
                                    }
                                }
                                prev = Some((sp, f));
                                last_kept = Some(sp);
                            }
                            None => {
                                prev = None;
                                last_kept = None;
                            }
                        }
                    }
                }
                if any
                    && let Ok(path) = batch.build()
                {
                    let mut col: gpui::Hsla = rgb(color).into();
                    col.a = alpha;
                    window.paint_path(path, col);
                }
                for (a, b, fm) in rim {
                    let mut pb = PathBuilder::stroke(width);
                    pb.move_to(a);
                    pb.line_to(b);
                    if let Ok(path) = pb.build() {
                        let mut col: gpui::Hsla = rgb(color).into();
                        col.a = alpha * fm.clamp(0.0, 1.0);
                        window.paint_path(path, col);
                    }
                }
            }

            // Hop arcs (under the markers), split into visible runs.
            // Each segment is stroked with a width that tapers at the
            // ends and alpha that fades in/out at the endpoints, so
            // the trace dissolves into its markers instead of stopping
            // abruptly mid-ocean (the hard cut look at the horizon).
            for (from, to) in &hops {
                let pts = arc_points(*from, *to, 64);
                let proj_pts: Vec<Option<Point<Pixels>>> =
                    pts.iter().map(|p| proj.project(*p)).collect();
                let n = proj_pts.len();
                let paint_seg = |window: &mut gpui::Window,
                                 a: Point<Pixels>,
                                 b: Point<Pixels>,
                                 t0: f32,
                                 t1: f32,
                                 limb: f32| {
                    let tm = (t0 + t1) * 0.5;
                    let edge = tm.min(1.0 - tm);
                    let taper = (edge / 0.18).clamp(0.0, 1.0) * limb;
                    let core_w = px(0.6 + 1.6 * taper);
                    let glow_w = px(1.5 + 4.0 * taper);
                    for (w, alpha) in [(glow_w, 0.16f32), (core_w, 0.85f32)] {
                        let mut pb = PathBuilder::stroke(w);
                        pb.move_to(a);
                        pb.line_to(b);
                        if let Ok(path) = pb.build() {
                            let mut col: gpui::Hsla = rgb(theme::WHITE).into();
                            col.a = alpha * (0.25 + 0.75 * taper);
                            window.paint_path(path, col);
                        }
                    }
                };
                for i in 0..n.saturating_sub(1) {
                    if let (Some(a), Some(b)) = (proj_pts[i], proj_pts[i + 1]) {
                        let limb = proj
                            .limb_fade(pts[i].add(pts[i + 1]).scale(0.5));
                        paint_seg(
                            window,
                            a,
                            b,
                            i as f32 / (n - 1) as f32,
                            (i + 1) as f32 / (n - 1) as f32,
                            limb,
                        );
                    }
                }
            }

            for marker in &markers {
                let Some(center) = proj.project_lat_lon(marker.lat, marker.lon) else {
                    continue;
                };
                let hovered = hover.is_some_and(|(la, lo)| la == marker.lat && lo == marker.lon);
                crate::map::paint_marker(window, center, marker.kind, pulse, hovered);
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
    fn pan_center_moves_points_with_the_cursor() {
        // Dragging right/down by (dx, dy) pixels should move a fixed
        // surface point right/down by roughly the same amount, at both
        // moderate and high latitude, and keep north up.
        let b = bounds();
        let focal = focal_px(b.size.height);
        for (clat, clon) in [(56.0, 18.0), (20.0, -40.0), (-30.0, 100.0)] {
            let cam = GlobeCamera {
                center_lat: clat,
                center_lon: clon,
                dist: 2.6,
            };
            let probe = (clat + 4.0, clon + 5.0);
            let p0 = cam
                .project_lat_lon(probe.0, probe.1, b, 0.30)
                .expect("probe visible");
            let center = lat_lon_to_vec3(clat, clon);
            let moved = pan_center(center, 24.0, 10.0, focal, cam.dist);
            let (nlat, nlon) = vec3_to_lat_lon(moved);
            let cam2 = GlobeCamera {
                center_lat: nlat,
                center_lon: nlon,
                dist: cam.dist,
            };
            let p1 = cam2
                .project_lat_lon(probe.0, probe.1, b, 0.30)
                .expect("probe still visible");
            let dx = f32::from(p1.x - p0.x);
            let dy = f32::from(p1.y - p0.y);
            assert!((dx - 24.0).abs() < 9.0, "dx {dx} at ({clat},{clon})");
            assert!((dy - 10.0).abs() < 9.0, "dy {dy} at ({clat},{clon})");
            // Yaw-only pan keeps the center latitude (north stays up).
            let yawed = pan_center(center, 30.0, 0.0, focal, cam.dist);
            let (ylat, _) = vec3_to_lat_lon(yawed);
            assert!((ylat - clat).abs() < 0.6, "yaw lat {clat} -> {ylat}");
        }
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
    fn strip_culling_is_conservative_and_effective() {
        // Camera over Gothenburg at default zoom: most of the world's
        // coastline strips sit on the far side and must be rejected by
        // their caps, while a strip under the view center survives.
        let cam = GlobeCamera {
            center_lat: 57.7089,
            center_lon: 11.9746,
            dist: 2.6,
        };
        let proj = GlobeProjector::new(&cam, bounds(), 0.30);
        let center_cap = (lat_lon_to_vec3(57.7089, 11.9746), 0.1f32);
        assert!(strip_maybe_visible(&proj, &center_cap));
        let far_cap = (lat_lon_to_vec3(-40.0, 170.0), 0.1f32);
        assert!(!strip_maybe_visible(&proj, &far_cap));

        // Correctness: a strip rejected by the cap test must not have
        // any point the strict per-point test would project.
        let caps = coast_caps();
        for (cap, strip) in caps.iter().zip(crate::map::coastlines().iter()) {
            if !strip_maybe_visible(&proj, cap)
                && strip.iter().any(|p| proj.project(*p).is_some())
            {
                panic!("culling dropped a visible strip");
            }
        }
        // Effect at close zoom (where interaction smoothness matters):
        // the visible cap shrinks to a small patch of the sphere, and the
        // per-strip caps must collapse the point work with it.
        let zoomed = GlobeCamera {
            center_lat: 57.7089,
            center_lon: 11.9746,
            dist: 1.15,
        };
        let zproj = GlobeProjector::new(&zoomed, bounds(), 0.30);
        let mut total = 0usize;
        let mut remaining = 0usize;
        for (caps, strips) in [
            (border_caps(), crate::map::country_borders()),
            (coast_caps(), crate::map::coastlines()),
        ] {
            for (cap, strip) in caps.iter().zip(strips.iter()) {
                total += strip.len();
                if strip_maybe_visible(&zproj, cap) {
                    remaining += strip.len();
                }
            }
        }
        // At maximum zoom the horizon is a small disc; three quarters
        // of the world's line work must be skipped outright.
        assert!(
            remaining * 3 < total * 2,
            "zoom culling keeps too much: {}/{}",
            remaining,
            total
        );
    }

    #[test]
    fn overlay_projection_cost() {
        // Informational (run with --nocapture): projecting every
        // border+coast point through the hoisted projector.
        let cam = GlobeCamera {
            center_lat: 57.7089,
            center_lon: 11.9746,
            dist: 2.6,
        };
        let proj = GlobeProjector::new(&cam, bounds(), 0.30);
        let t0 = std::time::Instant::now();
        let mut kept = 0usize;
        let mut total = 0usize;
        for strips in [crate::map::country_borders(), crate::map::coastlines()] {
            for strip in strips {
                total += strip.len();
                for p in strip {
                    if proj.project(*p).is_some() {
                        kept += 1;
                    }
                }
            }
        }
        eprintln!(
            "projected {kept}/{total} points in {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn dist_for_zoom_mapping() {
        assert!((dist_for_zoom(1.0) - 2.6).abs() < 0.01);
        assert!(dist_for_zoom(5.0) < dist_for_zoom(1.0));
        assert!(dist_for_zoom(5.0) > 1.5 && dist_for_zoom(5.0) < 1.8);
        assert!((dist_for_zoom(14.0) - 1.178).abs() < 0.01);
        assert!(dist_for_zoom(100.0) > 1.15 && dist_for_zoom(100.0) < 1.2);
        // Never shrinks past the full-disc view (dist 2.6 at zoom 1),
        // however far below 1 the zoom value goes.
        assert!((dist_for_zoom(0.01) - 2.6).abs() < 0.01);
        assert!((dist_for_zoom(0.5) - 2.6).abs() < 0.01);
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
