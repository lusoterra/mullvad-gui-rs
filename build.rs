//! Build script: rasterize Mullvad's geo landmass triangles
//! (`assets/geo/*.gl`, Float32 unit-sphere vertices + Uint32 indices) into a
//! PNG equirectangular world map at build time, so the GUI never pays the
//! rasterization cost at startup. Output: `$OUT_DIR/world.png`, embedded by
//! `src/assets.rs` as the `images/world.png` GPUI asset.
//!
//! The image is 960x504 (aspect 1.905:1, matching the 320x168 map box in the
//! main view) so GPUI's image fitting aligns it exactly with the marker
//! overlay projection (see `src/map.rs`).

use std::io::Cursor;
use std::path::PathBuf;

const W: u32 = 960;
const H: u32 = 504;
const LAND: [u8; 4] = [41, 77, 115, 255]; // theme::LAND (#294D73)

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let pos_path = manifest_dir.join("assets/geo/land_positions.gl");
    let idx_path = manifest_dir.join("assets/geo/land_triangle_indices.gl");
    println!("cargo:rerun-if-changed={}", pos_path.display());
    println!("cargo:rerun-if-changed={}", idx_path.display());
    println!("cargo:rerun-if-changed=build.rs");

    let pos_bytes = std::fs::read(&pos_path).expect("read land_positions.gl");
    let idx_bytes = std::fs::read(&idx_path).expect("read land_triangle_indices.gl");

    // Unit-sphere vertex (x, y, z) -> (lat, lon) degrees, matching the
    // rotation math of the original WebGL renderer:
    // vertex = (cos(lat)*sin(lon), sin(lat), cos(lat)*cos(lon)).
    let mut lat_lon = Vec::with_capacity(pos_bytes.len() / 12);
    for chunk in pos_bytes.chunks_exact(12) {
        let x = f32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let y = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let z = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
        let lat = y.clamp(-1.0, 1.0).asin().to_degrees();
        let lon = x.atan2(z).to_degrees();
        lat_lon.push((lat, lon));
    }

    let mut img = image::RgbaImage::new(W, H);
    let wf = W as f32;
    let hf = H as f32;
    let proj = |lat: f32, lon: f32| ((lon + 180.0) / 360.0 * wf, (90.0 - lat) / 180.0 * hf);

    for chunk in idx_bytes.chunks_exact(12) {
        let mut tri = [0u32; 3];
        for i in 0..3 {
            tri[i] = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let pts: [(f32, f32); 3] = [
            proj(lat_lon[tri[0] as usize].0, lat_lon[tri[0] as usize].1),
            proj(lat_lon[tri[1] as usize].0, lat_lon[tri[1] as usize].1),
            proj(lat_lon[tri[2] as usize].0, lat_lon[tri[2] as usize].1),
        ];
        // Skip triangles spanning the antimeridian.
        let crosses = pts.windows(2).any(|p| (p[0].0 - p[1].0).abs() > wf / 2.0)
            || (pts[2].0 - pts[0].0).abs() > wf / 2.0;
        if crosses {
            continue;
        }
        let min_x = pts.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
        let max_x = pts.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
        let min_y = pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
        let max_y = pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
        let x0 = min_x.floor().max(0.0) as i32;
        let x1 = max_x.ceil().min(wf - 1.0) as i32;
        let y0 = min_y.floor().max(0.0) as i32;
        let y1 = max_y.ceil().min(hf - 1.0) as i32;
        let (x0p, y0p) = pts[0];
        let (x1p, y1p) = pts[1];
        let (x2p, y2p) = pts[2];
        let denom = (y1p - y2p) * (x0p - x2p) + (x2p - x1p) * (y0p - y2p);
        if denom.abs() < 1e-9 {
            continue;
        }
        for py in y0..=y1 {
            for px in x0..=x1 {
                let cx = px as f32 + 0.5;
                let cy = py as f32 + 0.5;
                let a = ((y1p - y2p) * (cx - x2p) + (x2p - x1p) * (cy - y2p)) / denom;
                let b = ((y2p - y0p) * (cx - x2p) + (x0p - x2p) * (cy - y2p)) / denom;
                let c = 1.0 - a - b;
                if a >= 0.0 && b >= 0.0 && c >= 0.0 {
                    img.put_pixel(px as u32, py as u32, image::Rgba(LAND));
                }
            }
        }
    }

    let mut bytes = Vec::new();
    {
        let mut cursor = Cursor::new(&mut bytes);
        let encoder = image::codecs::png::PngEncoder::new(&mut cursor);
        image::ImageEncoder::write_image(
            encoder,
            img.as_raw(),
            W,
            H,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encode world map PNG");
    }
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("world.png"), bytes).expect("write world.png");
}
