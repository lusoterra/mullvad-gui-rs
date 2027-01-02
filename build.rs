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

const W: u32 = 2880;
const H: u32 = 1512;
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

    let mut positions_xyz: Vec<[f32; 3]> = Vec::with_capacity(pos_bytes.len() / 12);
    for chunk in pos_bytes.chunks_exact(12) {
        positions_xyz.push([
            f32::from_le_bytes(chunk[0..4].try_into().unwrap()),
            f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
            f32::from_le_bytes(chunk[8..12].try_into().unwrap()),
        ]);
    }
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(idx_bytes.len() / 12);
    for chunk in idx_bytes.chunks_exact(12) {
        tris.push([
            u32::from_le_bytes(chunk[0..4].try_into().unwrap()),
            u32::from_le_bytes(chunk[4..8].try_into().unwrap()),
            u32::from_le_bytes(chunk[8..12].try_into().unwrap()),
        ]);
    }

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

    // Antarctica: upstream's land triangles stop at -58.5 degrees and
    // have no Antarctic continent at all. Fill everything south of a
    // coarse coastline polyline (lon, lat) so the south polar cap is
    // present on the globe; the vector coast stroke for it is emitted
    // with the coastline strips below.
    const ANTARCTICA: &[(f64, f64)] = &[
        (-180.0, -67.0), (-165.0, -71.0), (-150.0, -72.5), (-135.0, -73.0),
        (-120.0, -73.5), (-105.0, -72.5), (-90.0, -71.0), (-75.0, -68.0),
        (-65.0, -64.0), (-58.0, -63.0), (-50.0, -61.5), (-40.0, -62.5),
        (-30.0, -64.0), (-20.0, -68.0), (-10.0, -69.5), (0.0, -70.0),
        (15.0, -69.5), (30.0, -69.0), (45.0, -68.0), (60.0, -67.0),
        (75.0, -66.5), (90.0, -66.8), (105.0, -66.5), (120.0, -66.0),
        (135.0, -65.0), (150.0, -64.0), (165.0, -65.0), (180.0, -67.0),
    ];
    {
        let coast_lat_at = |lon: f64| -> f64 {
            for w in ANTARCTICA.windows(2) {
                let (x0, y0) = w[0];
                let (x1, y1) = w[1];
                if lon >= x0 && lon <= x1 {
                    let t = (lon - x0) / (x1 - x0);
                    return y0 + t * (y1 - y0);
                }
            }
            ANTARCTICA[ANTARCTICA.len() - 1].1
        };
        for x in 0..W {
            let lon = x as f64 / W as f64 * 360.0 - 180.0;
            let coast = coast_lat_at(lon);
            let y0 = (((90.0 - coast) / 180.0 * H as f64).ceil() as i32).clamp(0, H as i32);
            for y in y0..H as i32 {
                img.put_pixel(x, y as u32, image::Rgba(LAND));
            }
        }
    }

    // Coastline outline: darken land pixels that touch ocean so borders
    // read crisply on both the 2D map and the globe (the official
    // renderer draws contour lines along the coast).
    {
        let src = img.clone();
        let outline = |c: u8| -> u8 { ((c as u16 * 2 + 24) / 3).min(255) as u8 };
        for y in 0..H {
            for x in 0..W {
                let p = src.get_pixel(x, y);
                if p[3] == 0 {
                    continue;
                }
                let ocean_neighbor = [(1i32, 0i32), (-1, 0), (0, 1), (0, -1)]
                    .iter()
                    .any(|(dx, dy)| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        nx < 0
                            || ny < 0
                            || nx >= W as i32
                            || ny >= H as i32
                            || src.get_pixel(nx as u32, ny as u32)[3] == 0
                    });
                if ocean_neighbor {
                    img.put_pixel(
                        x,
                        y,
                        image::Rgba([outline(p[0]), outline(p[1]), outline(p[2]), 255]),
                    );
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

    // Coastline polylines: edges used by exactly one triangle are the
    // land boundary. Chain them into strips (greedy walk) and emit a
    // binary blob (u32 strip count; per strip u32 point count + f32 xyz
    // triples) so the runtime can stroke vector coastlines that stay
    // crisp at any zoom, unlike the raster texture.
    {
        use std::collections::{HashMap, HashSet};
        let mut edge_count: HashMap<(u32, u32), u32> = HashMap::new();
        for t in &tris {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edge_count.entry((a.min(b), a.max(b))).or_insert(0) += 1;
            }
        }
        let boundary: Vec<(u32, u32)> = edge_count
            .into_iter()
            .filter(|(_, c)| *c == 1)
            .map(|(e, _)| e)
            .collect();
        let mut adj: HashMap<u32, Vec<u32>> = HashMap::new();
        for (a, b) in &boundary {
            adj.entry(*a).or_default().push(*b);
            adj.entry(*b).or_default().push(*a);
        }
        let ekey = |a: u32, b: u32| (a.min(b), a.max(b));
        let mut used: HashSet<(u32, u32)> = HashSet::new();
        let mut strips: Vec<Vec<u32>> = Vec::new();
        // Bound each strip's great-circle span (~0.3 rad): the runtime
        // culls whole strips by a bounding cap, and short strips make
        // that cap tight. Coast detail is unchanged - adjacent strips
        // share the split vertex.
        const MAX_ARC: f32 = 0.3;
        let chord = |i: u32, j: u32| -> f32 {
            let p = positions_xyz[i as usize];
            let q = positions_xyz[j as usize];
            let d = [
                (p[0] - q[0]) * (p[0] - q[0]),
                (p[1] - q[1]) * (p[1] - q[1]),
                (p[2] - q[2]) * (p[2] - q[2]),
            ];
            (d[0] + d[1] + d[2]).sqrt()
        };
        for &(a, b) in &boundary {
            if used.contains(&ekey(a, b)) {
                continue;
            }
            used.insert(ekey(a, b));
            let mut strip = vec![a, b];
            let mut arc = chord(a, b);
            let (mut prev, mut cur) = (a, b);
            loop {
                let next = adj.get(&cur).and_then(|ns| {
                    ns.iter()
                        .copied()
                        .find(|&n| n != prev && !used.contains(&ekey(cur, n)))
                });
                match next {
                    Some(n) => {
                        used.insert(ekey(cur, n));
                        let step = chord(cur, n);
                        if arc + step > MAX_ARC && strip.len() >= 2 {
                            strips.push(std::mem::take(&mut strip));
                            strip = vec![cur];
                            arc = 0.0;
                        }
                        strip.push(n);
                        arc += step;
                        prev = cur;
                        cur = n;
                        if cur == a {
                            break;
                        }
                    }
                    None => break,
                }
            }
            if strip.len() >= 2 {
                strips.push(strip);
            }
        }
        // Antarctica coast: densify the coarse polyline used for the
        // raster fill and emit it as bounded strips (shared split
        // vertices, like the triangle coast above).
        let mut ant_strips: Vec<Vec<[f32; 3]>> = Vec::new();
        {
            let mut pts: Vec<[f32; 3]> = Vec::new();
            let to_vec = |lon: f64, lat: f64| -> [f32; 3] {
                let phi = (lat as f32).to_radians();
                let theta = (lon as f32).to_radians();
                [phi.cos() * theta.sin(), phi.sin(), phi.cos() * theta.cos()]
            };
            let n = ANTARCTICA.len();
            for i in 0..n {
                let (x0, y0) = ANTARCTICA[i];
                let (mut x1, y1) = ANTARCTICA[(i + 1) % n];
                if x1 < x0 {
                    x1 += 360.0;
                }
                let steps = (((x1 - x0).abs().max((y1 - y0).abs()) / 1.5).ceil() as usize).max(1);
                for k in 0..steps {
                    let t = k as f64 / steps as f64;
                    pts.push(to_vec(x0 + t * (x1 - x0), y0 + t * (y1 - y0)));
                }
            }
            pts.push(pts[0]);
            let mut run: Vec<[f32; 3]> = Vec::new();
            let mut arc = 0.0f32;
            for w in pts.windows(2) {
                let (a, b) = (w[0], w[1]);
                let step = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
                if arc + step > MAX_ARC && run.len() >= 2 {
                    ant_strips.push(std::mem::take(&mut run));
                    run.push(a);
                    arc = 0.0;
                }
                run.push(b);
                arc += step;
            }
            if run.len() >= 2 {
                ant_strips.push(run);
            }
        }
        let total_points: usize = strips.iter().map(|s| s.len()).sum();
        eprintln!(
            "coastlines: {} strips, {} points ({} boundary edges), {} antarctica strips",
            strips.len(),
            total_points,
            boundary.len(),
            ant_strips.len()
        );
        let mut blob: Vec<u8> = Vec::new();
        blob.extend_from_slice(&((strips.len() + ant_strips.len()) as u32).to_le_bytes());
        for strip in &strips {
            blob.extend_from_slice(&(strip.len() as u32).to_le_bytes());
            for &vi in strip {
                for c in positions_xyz[vi as usize] {
                    blob.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        for strip in &ant_strips {
            blob.extend_from_slice(&(strip.len() as u32).to_le_bytes());
            for p in strip {
                for c in p {
                    blob.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        std::fs::write(out_dir.join("coast.bin"), blob).expect("write coast.bin");
    }

    // Country borders: upstream iOS ships `countries.geo.json` (the same
    // dataset its map outlines use). Convert every polygon ring to unit
    // sphere polylines (splitting at the antimeridian) in the same blob
    // format as coast.bin so borders stay crisp at any zoom.
    {
        let geo_path = manifest_dir.join("assets/geo/countries.geo.json");
        println!("cargo:rerun-if-changed={}", geo_path.display());
        let text = std::fs::read_to_string(&geo_path).expect("read countries.geo.json");
        let root: serde_json::Value =
            serde_json::from_str(&text).expect("parse countries.geo.json");
        let mut strips: Vec<Vec<[f32; 3]>> = Vec::new();
        let features = root["features"].as_array().cloned().unwrap_or_default();
        for feature in &features {
            let geom = &feature["geometry"];
            let gtype = geom["type"].as_str().unwrap_or("");
            // Normalize to a list of polygons, each a list of rings,
            // each ring a list of [lon, lat] helper via JSON traversal.
            let polys: Vec<&serde_json::Value> = match gtype {
                "Polygon" => vec![&geom["coordinates"]],
                "MultiPolygon" => geom["coordinates"]
                    .as_array()
                    .map(|a| a.iter().collect())
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            for poly in polys {
                let Some(rings) = poly.as_array() else { continue };
                for ring in rings {
                    let Some(coords) = ring.as_array() else {
                        continue;
                    };
                    let mut run: Vec<[f32; 3]> = Vec::new();
                    let mut prev_lon: Option<f64> = None;
                    let mut arc = 0.0f32;
                    let mut last_pt: Option<[f32; 3]> = None;
                    for c in coords {
                        let (Some(lon), Some(lat)) = (c[0].as_f64(), c[1].as_f64()) else {
                            continue;
                        };
                        if let Some(pl) = prev_lon
                            && (lon - pl).abs() > 180.0
                            && run.len() >= 2
                        {
                            strips.push(std::mem::take(&mut run));
                            arc = 0.0;
                            last_pt = None;
                        }
                        prev_lon = Some(lon);
                        let phi = (lat as f32).to_radians();
                        let theta = (lon as f32).to_radians();
                        let pt = [
                            phi.cos() * theta.sin(),
                            phi.sin(),
                            phi.cos() * theta.cos(),
                        ];
                        if let Some(l) = last_pt {
                            let d = [
                                (l[0] - pt[0]) * (l[0] - pt[0]),
                                (l[1] - pt[1]) * (l[1] - pt[1]),
                                (l[2] - pt[2]) * (l[2] - pt[2]),
                            ];
                            let step = (d[0] + d[1] + d[2]).sqrt();
                            if arc + step > 0.3 && run.len() >= 2 {
                                // Seed the new strip with the shared
                                // vertex: taking the run without it
                                // dropped the whole crossing segment,
                                // leaving visible gaps in long straight
                                // borders (e.g. Egypt/Libya at lon 25).
                                strips.push(std::mem::take(&mut run));
                                run.push(l);
                                arc = 0.0;
                            }
                            arc += step;
                            // Densify long segments by slerp so sparse
                            // geojson vertices (several degrees apart
                            // on straight borders) render as smooth
                            // sphere curves instead of chords.
                            let divs = (step / 0.025).ceil() as usize;
                            if divs > 1 {
                                let dot = (l[0] * pt[0] + l[1] * pt[1] + l[2] * pt[2])
                                    .clamp(-1.0, 1.0);
                                let ang = dot.acos();
                                let sin_ang = ang.sin();
                                if sin_ang > 1e-6 {
                                    for k in 1..divs {
                                        let t = k as f32 / divs as f32;
                                        let a = ((1.0 - t) * ang).sin() / sin_ang;
                                        let b = (t * ang).sin() / sin_ang;
                                        run.push([
                                            a * l[0] + b * pt[0],
                                            a * l[1] + b * pt[1],
                                            a * l[2] + b * pt[2],
                                        ]);
                                    }
                                }
                            }
                        }
                        last_pt = Some(pt);
                        run.push(pt);
                    }
                    if run.len() >= 2 {
                        strips.push(run);
                    }
                }
            }
        }
        let total_points: usize = strips.iter().map(|s| s.len()).sum();
        eprintln!(
            "country borders: {} strips, {} points",
            strips.len(),
            total_points
        );
        let mut blob: Vec<u8> = Vec::new();
        blob.extend_from_slice(&(strips.len() as u32).to_le_bytes());
        for strip in &strips {
            blob.extend_from_slice(&(strip.len() as u32).to_le_bytes());
            for p in strip {
                for c in p {
                    blob.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        std::fs::write(out_dir.join("borders.bin"), blob).expect("write borders.bin");
    }

    rasterize_logo(&manifest_dir, &out_dir);

    generate_i18n(&manifest_dir, &out_dir);
}

/// Rasterize `assets/images/logo-icon.svg` to a 512x512 PNG so the logo
/// stays crisp at any display scale (GPUI's SVG path is not HiDPI-sharp).
fn rasterize_logo(manifest_dir: &PathBuf, out_dir: &PathBuf) {
    let svg_path = manifest_dir.join("assets/images/logo-icon.svg");
    println!("cargo:rerun-if-changed={}", svg_path.display());
    let svg = std::fs::read(&svg_path).expect("read logo-icon.svg");
    let tree = resvg::usvg::Tree::from_data(&svg, &resvg::usvg::Options::default())
        .expect("parse logo-icon.svg");
    let size = 512u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).expect("logo pixmap");
    let ts = tree.size();
    let scale = size as f32 / ts.width().max(ts.height());
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let png = pixmap.encode_png().expect("encode logo png");
    std::fs::write(out_dir.join("logo-icon.png"), png).expect("write logo-icon.png");
}

/// Parse upstream .po catalogs (`assets/locales/<code>/*.po`, copied from the
/// Mullvad app's locale files) and emit static lookup tables:
/// `MESSAGES` and `RELAY_LOCATIONS`, each
/// `&[(&str /*locale*/, &[(&str /*msgid*/, &[&str /*forms*/])])]`
/// sorted by msgid for binary search at runtime. Contexts (msgctxt) are
/// ignored - keyed by msgid only - and plural entries are stored under both
/// the singular and plural msgid.
fn generate_i18n(manifest_dir: &PathBuf, out_dir: &PathBuf) {
    use std::collections::BTreeMap;
    let locales_dir = manifest_dir.join("assets/locales");
    let mut codes: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&locales_dir) {
        for e in entries.flatten() {
            if e.path().is_dir() {
                if let Some(name) = e.file_name().to_str() {
                    codes.push(name.to_string());
                }
            }
        }
    }
    codes.sort();

    let render_table = |file: &str| -> String {
        let mut tables = String::new();
        for code in &codes {
            let path = locales_dir.join(code).join(file);
            if !path.exists() {
                continue;
            }
            println!("cargo:rerun-if-changed={}", path.display());
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            // id -> forms (first entry wins, matching gettext context merging)
            let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for (id, plural_id, forms) in parse_po(&text) {
                if id.is_empty() || forms.iter().all(|f| f.is_empty()) {
                    continue;
                }
                map.entry(id.clone()).or_insert_with(|| forms.clone());
                if let Some(pid) = plural_id {
                    map.entry(pid).or_insert_with(|| forms.clone());
                }
            }
            tables.push_str(&format!("    ({code:?}, &[\n"));
            for (id, forms) in &map {
                tables.push_str(&format!(
                    "        ({id:?}, &[{}]),\n",
                    forms.iter().map(|f| format!("{f:?}")).collect::<Vec<_>>().join(", ")
                ));
            }
            tables.push_str("    ]),\n");
        }
        tables
    };

    let messages = render_table("messages.po");
    let relay_locations = render_table("relay-locations.po");
    let locales_list = codes
        .iter()
        .map(|c| format!("{c:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let generated = format!(
        "pub static LOCALES: &[&str] = &[{locales_list}];\n\
         pub static MESSAGES: &[(&str, &[(&str, &[&str])])] = &[\n{messages}];\n\
         pub static RELAY_LOCATIONS: &[(&str, &[(&str, &[&str])])] = &[\n{relay_locations}];\n"
    );
    std::fs::write(out_dir.join("i18n.rs"), generated).expect("write i18n.rs");
}

/// Minimal .po parser: returns (msgid, Option<msgid_plural>, msgstr forms).
fn parse_po(text: &str) -> Vec<(String, Option<String>, Vec<String>)> {
    let mut entries = Vec::new();
    for block in text.split("\n\n") {
        let mut current: Option<(bool, usize)> = None; // (is_msgstr, index)
        let mut cur_id = String::new();
        let mut cur_plural = String::new();
        let mut cur_forms: Vec<(usize, String)> = Vec::new();
        let mut started = false;
        for raw_line in block.lines() {
            let line = raw_line.trim();
            if line.starts_with("#") {
                continue;
            }
            if let Some(rest) = line.strip_prefix("msgid_plural") {
                current = Some((false, 1));
                cur_plural = unescape_first(rest);
                started = true;
            } else if let Some(rest) = line.strip_prefix("msgid") {
                current = Some((false, 0));
                cur_id = unescape_first(rest);
                started = true;
            } else if let Some(rest) = line.strip_prefix("msgstr") {
                let (idx, rest_str) = if let Some(bracket) = rest.find(']') {
                    let n: usize = rest[1..bracket].parse().unwrap_or(0);
                    (n, &rest[bracket + 1..])
                } else {
                    (0, rest)
                };
                current = Some((true, idx));
                cur_forms.push((idx, unescape_first(rest_str)));
                started = true;
            } else if line.starts_with('"') {
                match current {
                    Some((false, 0)) => cur_id.push_str(&unescape_first(line)),
                    Some((false, 1)) => cur_plural.push_str(&unescape_first(line)),
                    Some((true, idx)) => {
                        if let Some(last) = cur_forms.iter_mut().find(|(i, _)| *i == idx) {
                            last.1.push_str(&unescape_first(line));
                        }
                    }
                    _ => {}
                }
            }
        }
        if started && (!cur_id.is_empty() || !cur_forms.is_empty()) {
            cur_forms.sort_by_key(|(i, _)| *i);
            let forms: Vec<String> = cur_forms.into_iter().map(|(_, s)| s).collect();
            let plural_id = if cur_plural.is_empty() {
                None
            } else {
                Some(cur_plural)
            };
            entries.push((cur_id, plural_id, forms));
        }
    }
    entries
}

/// Extract and unescape the first string literal on a .po line fragment.
fn unescape_first(s: &str) -> String {
    let s = s.trim();
    let Some(start) = s.find('"') else {
        return String::new();
    };
    let mut out = String::new();
    let mut chars = s[start + 1..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some(other) => out.push(other),
                None => {}
            },
            _ => out.push(c),
        }
    }
    out
}
