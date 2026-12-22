//! The speaker icon, drawn in code so the repository holds no image file.
//! Used by build.rs for the program's file icon and at run time for the
//! tray icon. Pure arithmetic, tested on any OS.

/// Supersampling per axis for the anti-aliased edges.
const SAMPLES: u32 = 4;

/// True where the speaker's body covers the point (u, v), both 0.0 to 1.0
/// from the top left. A box and a cone opening to the right.
fn body(u: f32, v: f32) -> bool {
    let dy = (v - 0.5).abs();
    ((0.08..0.28).contains(&u) && dy <= 0.14)
        || ((0.28..0.52).contains(&u) && dy <= 0.14 + (u - 0.28) / 0.24 * 0.24)
}

/// The body and two sound waves.
fn sounding(u: f32, v: f32) -> bool {
    if body(u, v) {
        return true;
    }
    let (cx, cy) = (0.44, 0.5);
    let (dx, dy) = (u - cx, v - cy);
    if dx <= 0.0 || dy.abs() > dx * 1.1 {
        return false;
    }
    let d = (dx * dx + dy * dy).sqrt();
    let half = 0.045;
    (d - 0.24).abs() <= half || (d - 0.42).abs() <= half
}

/// The body and a cross in place of the waves.
fn silent(u: f32, v: f32) -> bool {
    let (dx, dy) = ((u - 0.78).abs(), (v - 0.5).abs());
    body(u, v) || (dx <= 0.16 && dy <= 0.16 && (dx - dy).abs() <= 0.06)
}

/// A `size` x `size` speaker in `rgb`, as RGBA rows from the top. Alpha
/// carries the shape; the colour is the same everywhere.
pub fn speaker(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    draw(size, rgb, sounding)
}

/// [`speaker`] with a cross in place of the sound waves.
#[allow(dead_code)]
pub fn speaker_muted(size: u32, rgb: [u8; 3]) -> Vec<u8> {
    draw(size, rgb, silent)
}

fn draw(size: u32, rgb: [u8; 3], covers: fn(f32, f32) -> bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let n = (SAMPLES * SAMPLES) as f32;
    for y in 0..size {
        for x in 0..size {
            let mut hit = 0;
            for sy in 0..SAMPLES {
                for sx in 0..SAMPLES {
                    let u = (x as f32 + (sx as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    let v = (y as f32 + (sy as f32 + 0.5) / SAMPLES as f32) / size as f32;
                    if covers(u, v) {
                        hit += 1;
                    }
                }
            }
            let a = (hit as f32 / n * 255.0).round() as u8;
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], a]);
        }
    }
    out
}

/// One icon image as Windows stores it in an .ico file and as
/// CreateIconFromResourceEx takes it: a BITMAPINFOHEADER of twice the
/// height, BGRA rows from the bottom, then an all-zero AND mask (the alpha
/// channel decides).
pub fn icon_image(size: u32, rgba: &[u8]) -> Vec<u8> {
    let mask_row = size.div_ceil(32) * 4;
    let pixels = size * size * 4;
    let mut out = Vec::with_capacity((40 + pixels + mask_row * size) as usize);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(size as i32).to_le_bytes());
    out.extend_from_slice(&(2 * size as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(pixels + mask_row * size).to_le_bytes());
    out.extend_from_slice(&[0; 16]); // resolution, colours used and important
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    out.resize(out.len() + (mask_row * size) as usize, 0);
    out
}

/// An .ico file holding the speaker at each of `sizes` (each 1 to 256).
/// Used by build.rs for the file icon.
#[allow(dead_code)]
pub fn ico(sizes: &[u32], rgb: [u8; 3]) -> Vec<u8> {
    let images: Vec<Vec<u8>> = sizes
        .iter()
        .map(|&s| icon_image(s, &speaker(s, rgb)))
        .collect();
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(sizes.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * sizes.len() as u32;
    for (&s, img) in sizes.iter().zip(&images) {
        let side = if s >= 256 { 0 } else { s as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(img.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += img.len() as u32;
    }
    for img in images {
        out.extend_from_slice(&img);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_layout() {
        let rgba = speaker(16, [1, 2, 3]);
        assert_eq!(rgba.len(), 16 * 16 * 4);
        let img = icon_image(16, &rgba);
        // header + pixels + a 4-byte mask row per line
        assert_eq!(img.len(), 40 + 16 * 16 * 4 + 4 * 16);
        assert_eq!(&img[8..12], &32i32.to_le_bytes());
    }

    #[test]
    fn shape_is_drawn() {
        let s = 32;
        let rgba = speaker(s, [255, 255, 255]);
        let alpha = |x: u32, y: u32| rgba[((y * s + x) * 4 + 3) as usize];
        // Inside the box, the empty corner, and the empty gap between the
        // cone and the first wave on the middle line.
        assert_eq!(alpha(5, 16), 255);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(alpha(31, 0), 0);
        assert!((0..s).map(|x| alpha(x, 16)).filter(|&a| a == 0).count() > 3);
    }

    #[test]
    fn muted_has_a_cross() {
        let s = 32;
        let rgba = speaker_muted(s, [255, 255, 255]);
        let alpha = |x: u32, y: u32| rgba[((y * s + x) * 4 + 3) as usize];
        // The box, the middle of the cross and, unlike the waves, nothing
        // straight above that middle.
        assert_eq!(alpha(5, 16), 255);
        assert!(alpha(25, 16) > 128);
        assert_eq!(alpha(25, 11), 0);
        // The gap between the cone and the cross.
        assert_eq!(alpha(18, 16), 0);
    }

    #[test]
    fn ico_directory() {
        let f = ico(&[16, 32], [0, 0, 0]);
        assert_eq!(&f[0..6], &[0, 0, 1, 0, 2, 0]);
        let first = u32::from_le_bytes(f[18..22].try_into().unwrap());
        assert_eq!(first, 6 + 32);
        let size0 = u32::from_le_bytes(f[14..18].try_into().unwrap());
        let second = u32::from_le_bytes(f[34..38].try_into().unwrap());
        assert_eq!(second, first + size0);
        assert_eq!(f.len() as u32, second + u32::from_le_bytes(f[30..34].try_into().unwrap()));
    }
}
