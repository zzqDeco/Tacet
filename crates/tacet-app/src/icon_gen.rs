//! Pure-Rust macOS `.iconset` rasterizer rendering an authentic Bravura Treble Clef on warm ivory paper.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use tacet_engraving::{outline_smufl_glyph, MusicFontTheme, PathCmdSp, PointSp};

#[derive(Clone, Copy)]
struct Seg {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}

fn flatten_commands(cmds: &[PathCmdSp]) -> Vec<Seg> {
    let mut segs = Vec::with_capacity(256);
    let mut cur = PointSp::new(0.0, 0.0);
    let mut start = cur;
    for cmd in cmds {
        match *cmd {
            PathCmdSp::MoveTo(p) => {
                cur = p;
                start = p;
            }
            PathCmdSp::LineTo(p) => {
                segs.push(Seg {
                    x0: cur.x,
                    y0: cur.y,
                    x1: p.x,
                    y1: p.y,
                });
                cur = p;
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                let p0 = cur;
                let steps = 8;
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let mt = 1.0 - t;
                    let nx = mt * mt * mt * p0.x
                        + 3.0 * mt * mt * t * ctrl1.x
                        + 3.0 * mt * t * t * ctrl2.x
                        + t * t * t * to.x;
                    let ny = mt * mt * mt * p0.y
                        + 3.0 * mt * mt * t * ctrl1.y
                        + 3.0 * mt * t * t * ctrl2.y
                        + t * t * t * to.y;
                    segs.push(Seg {
                        x0: cur.x,
                        y0: cur.y,
                        x1: nx,
                        y1: ny,
                    });
                    cur = PointSp::new(nx, ny);
                }
            }
            PathCmdSp::Close => {
                if (cur.x - start.x).abs() > 1e-4 || (cur.y - start.y).abs() > 1e-4 {
                    segs.push(Seg {
                        x0: cur.x,
                        y0: cur.y,
                        x1: start.x,
                        y1: start.y,
                    });
                }
                cur = start;
            }
        }
    }
    segs
}

fn winding_contains(segs: &[Seg], x: f32, y: f32) -> bool {
    let mut winding = 0i32;
    for s in segs {
        if s.y0 <= y {
            if s.y1 > y && ((s.x1 - s.x0) * (y - s.y0) - (x - s.x0) * (s.y1 - s.y0)) > 0.0 {
                winding += 1;
            }
        } else if s.y1 <= y && ((s.x1 - s.x0) * (y - s.y0) - (x - s.x0) * (s.y1 - s.y0)) < 0.0 {
            winding -= 1;
        }
    }
    winding != 0
}

fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - r
}

fn render_icon_rgba(size: u32, segs: &[Seg]) -> Vec<u8> {
    let s = size as f32;
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let hw = s * 0.42;
    let hh = s * 0.42;
    let radius = s * 0.19;
    let cx = s * 0.5;
    let cy = s * 0.5;
    let staff_top = s * 0.34;
    let staff_sp = s * 0.08;
    let line_half = (s * 0.009).max(0.5);

    for py in 0..size {
        for px in 0..size {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let d = rounded_rect_sdf(x, y, cx, cy, hw, hh, radius);
            if d > 1.5 {
                continue;
            }
            let alpha = (0.5 - d).clamp(0.0, 1.0);

            // Subtle warm ivory paper gradient
            let t = ((y - (cy - hh)) / (2.0 * hh)).clamp(0.0, 1.0);
            let mut r = 252.0 - t * 14.0;
            let mut g = 249.0 - t * 17.0;
            let mut b = 241.0 - t * 22.0;

            // Hairline border around squircle
            if d > -s * 0.015 {
                r = r * 0.85 + 185.0 * 0.15;
                g = g * 0.85 + 175.0 * 0.15;
                b = b * 0.85 + 158.0 * 0.15;
            }

            // Five delicate engraved staff lines
            let in_staff_x = x >= cx - hw * 0.84 && x <= cx + hw * 0.84;
            if in_staff_x {
                for line in 0..5 {
                    let ly = staff_top + line as f32 * staff_sp;
                    if (y - ly).abs() <= line_half {
                        r = 165.0;
                        g = 158.0;
                        b = 148.0;
                    }
                }
            }

            // 2x2 (or 4x4 for small icons) supersampled Bravura G-Clef in deep espresso ink
            let sub = if size <= 64 { 4 } else { 2 };
            let inv = 1.0 / sub as f32;
            let mut hits = 0u32;
            for sy in 0..sub {
                for sx in 0..sub {
                    let u = (px as f32 + (sx as f32 + 0.5) * inv) / s;
                    let v = (py as f32 + (sy as f32 + 0.5) * inv) / s;
                    if winding_contains(segs, u, v) {
                        hits += 1;
                    }
                }
            }
            if hits > 0 {
                let cov = hits as f32 / (sub * sub) as f32;
                // Ink color (#1C1B18) with slight cobalt accent sheen at base? Keep pure engraving ink!
                r = r * (1.0 - cov) + 28.0 * cov;
                g = g * (1.0 - cov) + 27.0 * cov;
                b = b * (1.0 - cov) + 24.0 * cov;
            }

            let idx = ((py * size + px) * 4) as usize;
            buf[idx] = r.round().clamp(0.0, 255.0) as u8;
            buf[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            buf[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            buf[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }
    buf
}

fn encode_png_bytes(size: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(rgba)?;
    }
    Ok(out)
}

fn write_png(path: &Path, size: u32, rgba: &[u8]) -> Result<()> {
    let bytes = encode_png_bytes(size, rgba)?;
    fs::write(path, bytes)
        .with_context(|| format!("failed to write icon PNG {}", path.display()))?;
    Ok(())
}

fn normalized_clef_segments() -> Result<Vec<Seg>> {
    let raw_cmds = outline_smufl_glyph(
        MusicFontTheme::Bravura,
        '\u{E050}',
        PointSp::new(0.0, 0.0),
        1.0,
    )
    .context("missing Bravura G-clef outline")?;

    // Normalize clef outline into unit `[0,1]x[0,1]` icon coordinates centered around the staff.
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let flat_raw = flatten_commands(&raw_cmds);
    for s in &flat_raw {
        for (px, py) in [(s.x0, s.y0), (s.x1, s.y1)] {
            min_x = min_x.min(px);
            max_x = max_x.max(px);
            min_y = min_y.min(py);
            max_y = max_y.max(py);
        }
    }
    let w = (max_x - min_x).max(1e-3);
    let h = (max_y - min_y).max(1e-3);
    let scale = 0.62 / h;
    let tx = 0.5 - (min_x + w * 0.5) * scale;
    let ty = 0.51 - (min_y + h * 0.5) * scale;

    Ok(flat_raw
        .into_iter()
        .map(|s| Seg {
            x0: s.x0 * scale + tx,
            y0: s.y0 * scale + ty,
            x1: s.x1 * scale + tx,
            y1: s.y1 * scale + ty,
        })
        .collect())
}

/// Writes all 10 standard macOS `.iconset` PNG sizes into `out_dir`.
pub fn generate_macos_iconset(out_dir: &Path) -> Result<()> {
    fs::create_dir_all(out_dir)
        .with_context(|| format!("failed to create iconset dir {}", out_dir.display()))?;

    let norm_segs = normalized_clef_segments()?;

    let specs = [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ];

    for (name, size) in specs {
        let rgba = render_icon_rgba(size, &norm_segs);
        write_png(&out_dir.join(name), size, &rgba)?;
    }
    Ok(())
}

/// Writes a multi-resolution PNG-compressed Windows `.ico` file (`16..=256 px`).
pub fn generate_windows_ico(out_path: &Path) -> Result<()> {
    if let Some(parent) = out_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("failed to create ICO dir {}", parent.display()))?;
        }
    }

    let norm_segs = normalized_clef_segments()?;
    let sizes: [u32; 6] = [16, 32, 48, 64, 128, 256];
    let mut frames: Vec<(u32, Vec<u8>)> = Vec::with_capacity(sizes.len());
    for size in sizes {
        let rgba = render_icon_rgba(size, &norm_segs);
        frames.push((size, encode_png_bytes(size, &rgba)?));
    }

    let count = frames.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR header: reserved=0, type=1 (ICO), count
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = (6 + 16 * frames.len()) as u32;
    for (size, png_bytes) in &frames {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        ico.push(dim); // bWidth
        ico.push(dim); // bHeight
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(png_bytes.len() as u32).to_le_bytes()); // dwBytesInRes
        ico.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += png_bytes.len() as u32;
    }
    for (_, png_bytes) in &frames {
        ico.extend_from_slice(png_bytes);
    }

    fs::write(out_path, ico)
        .with_context(|| format!("failed to write Windows ICO {}", out_path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_ico_encodes_six_valid_png_frames() {
        let tmp = std::env::temp_dir().join(format!("tacet-ico-test-{}.ico", std::process::id()));
        generate_windows_ico(&tmp).unwrap();
        let data = fs::read(&tmp).unwrap();
        let _ = fs::remove_file(&tmp);

        assert!(data.len() > 6 + 16 * 6);
        assert_eq!(&data[0..4], &[0, 0, 1, 0]);
        let count = u16::from_le_bytes([data[4], data[5]]);
        assert_eq!(count, 6);
        for i in 0..6usize {
            let entry = &data[6 + i * 16..6 + (i + 1) * 16];
            let len = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let off = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            assert!(off + len <= data.len());
            assert_eq!(&data[off..off + 8], b"\x89PNG\r\n\x1a\n");
        }
    }
}
