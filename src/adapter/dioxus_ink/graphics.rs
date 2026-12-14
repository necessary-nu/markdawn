use base64::Engine;
use dioxus_ink::PixelImage;
use mathml_core::Renderer as MathRenderer;
use percent_encoding::percent_decode_str;
use std::{
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    path::Path,
    sync::{Mutex, OnceLock},
};

type GraphicResult = Option<(PixelImage, usize, usize)>;

fn math_renderer() -> &'static MathRenderer {
    static RENDERER: OnceLock<MathRenderer> = OnceLock::new();
    RENDERER.get_or_init(MathRenderer::default)
}

fn cache() -> &'static Mutex<HashMap<u64, GraphicResult>> {
    static CACHE: OnceLock<Mutex<HashMap<u64, GraphicResult>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn cache_key(parts: &[&[u8]]) -> u64 {
    let mut h = DefaultHasher::new();
    for part in parts {
        part.hash(&mut h);
    }
    h.finish()
}

fn cached_or_compute(key: u64, build: impl FnOnce() -> GraphicResult) -> GraphicResult {
    if let Ok(guard) = cache().lock()
        && let Some(hit) = guard.get(&key)
    {
        return hit.clone();
    }
    let result = build();
    if let Ok(mut guard) = cache().lock() {
        if guard.len() >= 200
            && let Some(oldest) = guard.keys().next().copied()
        {
            guard.remove(&oldest);
        }
        guard.insert(key, result.clone());
    }
    result
}

pub(crate) fn parse_hex_rgb(color: Option<&str>) -> Option<[u8; 3]> {
    let hex = color?.strip_prefix('#')?;
    if hex.len() == 6 {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        Some([r, g, b])
    } else if hex.len() == 3 {
        let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
        let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
        let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
        Some([r, g, b])
    } else {
        None
    }
}

fn unpremultiply_rgba(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for px in data.as_chunks::<4>().0 {
        let a = px[3];
        if a == 0 || a == 255 {
            out.extend_from_slice(px);
        } else {
            let af = u16::from(a);
            let r = ((u16::from(px[0]) * 255 + af / 2) / af).min(255) as u8;
            let g = ((u16::from(px[1]) * 255 + af / 2) / af).min(255) as u8;
            let b = ((u16::from(px[2]) * 255 + af / 2) / af).min(255) as u8;
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    out
}

fn rasterize_svg(
    svg_str: &str,
    bg_rgb: Option<[u8; 3]>,
    pad_px: u32,
    cell_px: (u16, u16),
    max_cols: usize,
    max_rows: usize,
) -> GraphicResult {
    let opts = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_str(svg_str, &opts).ok()?;
    let size = tree.size();
    let src_w = size.width();
    let src_h = size.height();
    if src_w <= 0.0 || src_h <= 0.0 {
        return None;
    }
    let max_w = (max_cols.max(4) * usize::from(cell_px.0.max(1))) as f32;
    let max_h = (max_rows.max(2) * usize::from(cell_px.1.max(1))) as f32;
    let pad = pad_px as f32;
    let avail_w = (max_w - pad * 2.0).max(16.0);
    let avail_h = (max_h - pad * 2.0).max(16.0);
    let scale = (avail_w / src_w).min(avail_h / src_h).min(1.0);
    let out_w = ((src_w * scale).ceil() as u32 + pad_px * 2).max(1);
    let out_h = ((src_h * scale).ceil() as u32 + pad_px * 2).max(1);

    let mut pixmap = resvg::tiny_skia::Pixmap::new(out_w, out_h)?;
    if let Some([r, g, b]) = bg_rgb {
        pixmap.fill(resvg::tiny_skia::Color::from_rgba8(r, g, b, 255));
    }
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(pad, pad);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    let rgba = if bg_rgb.is_some() {
        pixmap.data().to_vec()
    } else {
        unpremultiply_rgba(pixmap.data())
    };
    let mut img = PixelImage::from_rgba(out_w, out_h, rgba);
    if let Some(bg) = bg_rgb {
        img = img.with_background(bg);
    }
    let (cols, rows) = img.cell_size(cell_px);
    Some((img, cols, rows))
}

/// Render LaTeX math via `mathml-core` (STIX Two Math) → SVG → `PixelImage`.
pub(crate) fn render_math_graphic(
    latex: &str,
    fg_hex: &str,
    bg_rgb: Option<[u8; 3]>,
    cell_px: (u16, u16),
    max_cols: usize,
) -> GraphicResult {
    let key = cache_key(&[
        b"math",
        latex.as_bytes(),
        fg_hex.as_bytes(),
        &bg_rgb.unwrap_or([0, 0, 0]),
        &[u8::from(bg_rgb.is_some())],
        &cell_px.0.to_le_bytes(),
        &cell_px.1.to_le_bytes(),
        &max_cols.to_le_bytes(),
    ]);
    cached_or_compute(key, || {
        let font_size = (f64::from(cell_px.1.max(12)) * 1.45).clamp(24.0, 48.0);
        let raw_svg = math_renderer()
            .clone()
            .with_font_size(font_size)
            .render_latex(latex)
            .ok()?;
        let colored = raw_svg.replace("currentColor", fg_hex);
        rasterize_svg(&colored, bg_rgb, 6, cell_px, max_cols, 12)
    })
}

fn decode_data_uri(uri: &str) -> Option<(String, Vec<u8>)> {
    let rest = uri.strip_prefix("data:")?;
    let (meta, payload) = rest.split_once(',')?;
    let mime = meta.split(';').next().unwrap_or("").to_ascii_lowercase();
    let bytes = if meta.split(';').any(|p| p.eq_ignore_ascii_case("base64")) {
        let cleaned: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
        base64::engine::general_purpose::STANDARD
            .decode(cleaned)
            .ok()?
    } else {
        percent_decode_str(payload).collect::<Vec<u8>>()
    };
    Some((mime, bytes))
}

fn rasterize_encoded_image(
    bytes: &[u8],
    bg_rgb: Option<[u8; 3]>,
    cell_px: (u16, u16),
    max_cols: usize,
    max_rows: usize,
) -> GraphicResult {
    let decoded = image::load_from_memory(bytes).ok()?;
    let max_w = (max_cols.max(4) * usize::from(cell_px.0.max(1))) as u32;
    let max_h = (max_rows.max(2) * usize::from(cell_px.1.max(1))) as u32;
    let resized = if decoded.width() > max_w || decoded.height() > max_h {
        decoded.resize(max_w, max_h, image::imageops::FilterType::Triangle)
    } else {
        decoded
    };
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut img = PixelImage::from_rgba(w, h, rgba.into_raw());
    if let Some(bg) = bg_rgb {
        img = img.with_background(bg);
    }
    let (cols, rows) = img.cell_size(cell_px);
    Some((img, cols, rows))
}

/// Decode a `data:` image/SVG URI or local image path into a `PixelImage`.
pub(crate) fn render_image_graphic(
    dest: &str,
    bg_rgb: Option<[u8; 3]>,
    cell_px: (u16, u16),
    max_cols: usize,
    max_rows: usize,
) -> GraphicResult {
    let key = cache_key(&[
        b"img",
        dest.as_bytes(),
        &bg_rgb.unwrap_or([0, 0, 0]),
        &[u8::from(bg_rgb.is_some())],
        &cell_px.0.to_le_bytes(),
        &cell_px.1.to_le_bytes(),
        &max_cols.to_le_bytes(),
        &max_rows.to_le_bytes(),
    ]);
    cached_or_compute(key, || {
        if let Some((mime, bytes)) = decode_data_uri(dest) {
            if mime == "image/svg+xml" {
                let svg = std::str::from_utf8(&bytes).ok()?;
                return rasterize_svg(svg, bg_rgb, 4, cell_px, max_cols, max_rows);
            }
            if mime.starts_with("image/") {
                return rasterize_encoded_image(&bytes, bg_rgb, cell_px, max_cols, max_rows);
            }
            return None;
        }
        let path_str = dest.strip_prefix("file://").unwrap_or(dest);
        if path_str.contains("://") {
            return None;
        }
        let path = Path::new(path_str);
        if !path.is_file() {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        let is_svg = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
        if is_svg {
            let svg = std::str::from_utf8(&bytes).ok()?;
            rasterize_svg(svg, bg_rgb, 4, cell_px, max_cols, max_rows)
        } else {
            rasterize_encoded_image(&bytes, bg_rgb, cell_px, max_cols, max_rows)
        }
    })
}
