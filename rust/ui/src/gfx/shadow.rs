//! Soft shadows like WPF's DropShadowEffect: a blurred box, kept once per radius and color and
//! stretched in nine parts over boxes of any size.

use super::*;

/// Size and corner in pixels, the blur in pixels (as bits), and the color.
pub(super) type Key = (u32, u32, u32, u32, u32);

/// The weights of WPF's blur: a Gaussian that ends at the BlurRadius, three deviations out.
fn weights(blur: f32) -> Vec<f32> {
    let (sigma, radius) = (blur / 3.0, blur.ceil() as usize);
    let w: Vec<f32> = (0..=radius * 2).map(|i| (-((i as f32 - radius as f32) / sigma).powi(2) / 2.0).exp()).collect();
    let sum: f32 = w.iter().sum();
    w.into_iter().map(|x| x / sum).collect()
}

/// Blurs every row and turns the grid on its side, so that doing it twice blurs both ways and turns it back.
fn blur_rows(values: &[f32], w: usize, weights: &[f32]) -> Vec<f32> {
    let (h, radius) = (values.len() / w, weights.len() / 2);
    let mut out = vec![0.0; values.len()];
    for (y, row) in values.chunks_exact(w).enumerate() {
        for x in 0..w {
            let (from, to) = (x.saturating_sub(radius), (x + radius).min(w - 1));
            out[x * h + y] = (from..=to).map(|k| row[k] * weights[k + radius - x]).sum();
        }
    }
    out
}

fn blurred(values: Vec<f32>, w: usize, blur: f32) -> Vec<f32> {
    if blur <= 0.0 || w == 0 || values.is_empty() {
        return values;
    }
    let (weights, h) = (weights(blur), values.len() / w);
    blur_rows(&blur_rows(&values, w, &weights), h, &weights)
}

fn colored(alpha: &[f32], w: usize, color: Color) -> Pixels {
    let strength = color.a() as f32 / 255.0;
    let data = alpha
        .iter()
        .flat_map(|a| {
            let a = a * strength;
            [color.b() as f32 * a, color.g() as f32 * a, color.r() as f32 * a, 255.0 * a].map(|v| v.round() as u8)
        })
        .collect();
    Pixels { w: w as u32, h: (alpha.len() / w) as u32, data }
}

/// The shadow of a rounded `w` x `h` box (pixels), larger by the blur on every side.
fn boxed(w: u32, h: u32, corner: u32, blur: f32, color: Color) -> Pixels {
    let blur_px = blur.ceil() as u32;
    let full = (w + blur_px * 2) as usize;
    let (hw, hh, r) = (w as f32 / 2.0, h as f32 / 2.0, (corner as f32).min(w.min(h) as f32 / 2.0));
    let mut mask = Vec::with_capacity(full * (h + blur_px * 2) as usize);
    for y in 0..h + blur_px * 2 {
        for x in 0..w + blur_px * 2 {
            // how far the middle of this pixel is outside the rounded box
            let dx = (x as f32 + 0.5 - blur_px as f32 - hw).abs() - hw + r;
            let dy = (y as f32 + 0.5 - blur_px as f32 - hh).abs() - hh + r;
            let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
            mask.push((0.5 - outside).clamp(0.0, 1.0));
        }
    }
    colored(&blurred(mask, full, blur), full, color)
}

pub(super) fn draw(c: &Canvas, r: Rect, radius: f32, blur: f32, color: Color) {
    let px = |v: f32| (v * c.scale).round().max(0.0) as u32;
    let (corner, blur) = (px(radius), (blur * c.scale).max(0.0));
    let spread = blur.ceil() as u32;
    // Beyond this size only the straight middle grows, so the same picture serves every box.
    let end = corner + spread + 1;
    let (w, h) = (px(r.w), px(r.h));
    if w == 0 || h == 0 || color.a() == 0 {
        return;
    }
    let key = (w.min(end * 2 + 1), h.min(end * 2 + 1), corner, blur.to_bits(), color.0);
    let found = c.f.shadows.borrow().get(&key).cloned();
    let Some(bitmap) = found.or_else(|| {
        let made = Image::new(&boxed(key.0, key.1, corner, blur, color)).ok()?.bitmap;
        let mut kept = c.f.shadows.borrow_mut();
        if kept.len() > 24 {
            kept.clear(); // opacities tried with the slider
        }
        kept.insert(key, made.clone());
        Some(made)
    }) else {
        return;
    };

    let cuts = |have: u32, want: u32| {
        let (have, want) = ((have + spread * 2) as f32, (want + spread * 2) as f32);
        let edge = (end + spread) as f32;
        if have == want { [(0.0, have, 0.0, want), (0.0, 0.0, 0.0, 0.0), (0.0, 0.0, 0.0, 0.0)] }
        else { [(0.0, edge, 0.0, edge), (edge, edge + 1.0, edge, want - edge), (have - edge, have, want - edge, want)] }
    };
    let (left, top) = ((r.x * c.scale).round() - spread as f32, (r.y * c.scale).round() - spread as f32);
    // In whole pixels and without edge smoothing, so the parts meet without a seam.
    let to_px = Matrix { M11: 1.0 / c.scale, M12: 0.0, M21: 0.0, M22: 1.0 / c.scale, M31: 0.0, M32: 0.0 };
    c.transform(to_px, |c| unsafe {
        c.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_ALIASED);
        for (sy, sy2, dy, dy2) in cuts(key.1, h) {
            for (sx, sx2, dx, dx2) in cuts(key.0, w) {
                if dx2 > dx && dy2 > dy {
                    let from = D2D_RECT_F { left: sx, top: sy, right: sx2, bottom: sy2 };
                    let to = D2D_RECT_F { left: left + dx, top: top + dy, right: left + dx2, bottom: top + dy2 };
                    c.rt.DrawBitmap(&bitmap, Some(&to), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, Some(&from));
                }
            }
        }
        c.rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
    });
}

impl Pixels {
    /// The shadow this picture casts (an effect on a shape that isn't a box): `blur` pixels, rounded up,
    /// larger on every side.
    pub fn shadow(&self, blur: f32, color: Color) -> Pixels {
        let blur_px = blur.ceil() as u32;
        let (w, full) = (self.w as usize, (self.w + blur_px * 2) as usize);
        let mut mask = vec![0.0; full * (self.h + blur_px * 2) as usize];
        for (i, p) in self.data.chunks_exact(4).enumerate() {
            mask[(i / w + blur_px as usize) * full + i % w + blur_px as usize] = p[3] as f32 / 255.0;
        }
        colored(&blurred(mask, full, blur), full, color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nine_parts_equal_the_whole() {
        let black = Color::BLACK;
        for (w, h) in [(40, 40), (90, 61), (31, 120)] {
            let direct = boxed(w, h, 6, 8.0, black);
            let drawn = draw_pixels(Size::new(w as f32 + 16.0, h as f32 + 16.0), 1.0, |c| c.shadow(Rect::new(8.0, 8.0, w as f32, h as f32), 6.0, 8.0, black));
            let off = direct.data.iter().zip(&drawn.data).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(off <= Some(1), "{w}x{h}: {off:?}");
        }
    }

    /// The alpha along the middle row and along the diagonal, from WPF's own rendering of the effect.
    #[test]
    fn the_blur_is_wpfs() {
        let cases: [(f32, f32, &[u8], &[u8]); 3] = [
            (1.0, 12.0, &[1, 3, 7, 12, 20, 32, 47, 67, 89, 114], &[1, 3, 9, 18, 35, 58, 88]),
            (1.0, 22.0, &[1, 2, 3, 5, 7, 10, 14, 18, 24, 30, 38, 47, 57, 68, 80, 92, 106, 120], &[1, 2, 4, 7, 11, 16, 23, 32, 43, 57, 72, 88]),
            (1.25, 20.0, &[1, 1, 2, 3, 5, 7, 9, 12, 16, 20, 25, 31, 38, 46, 54, 64, 74, 85, 96, 108, 120], &[1, 2, 3, 5, 8, 11, 16, 22, 30, 39, 50, 62, 76, 91]),
        ];
        for (scale, blur, row, diagonal) in cases {
            let p = draw_pixels(Size::new(200.0, 160.0), scale, |c| c.shadow(Rect::new(40.0, 40.0, 120.0, 80.0), 14.0, blur, Color::BLACK));
            let edge = (40.0 * scale) as u32;
            for (i, want) in row.iter().rev().enumerate() {
                let got = p.at(edge - 1 - i as u32, p.h / 2)[3];
                assert!(got.abs_diff(*want) <= 3, "blur {blur}, {i} out: {got} instead of {want}");
            }
            // The corner's last pixel outside the box is where its diagonal leaves the round corner.
            let inside = edge + (14.0 * scale * (1.0 - std::f32::consts::FRAC_1_SQRT_2)) as u32;
            for (i, want) in diagonal.iter().rev().enumerate() {
                let at = inside - 1 - i as u32;
                let got = p.at(at, at)[3];
                assert!(got.abs_diff(*want) <= 6, "blur {blur}, {i} out on the diagonal: {got} instead of {want}");
            }
        }
    }
}
