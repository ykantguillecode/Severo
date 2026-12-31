//! Blurs, background, line openings and downscaling.

use std::collections::VecDeque;

use crate::Plane;

fn transpose(src: &[f32], w: usize, h: usize) -> Vec<f32> {
    let mut out = vec![0.0; src.len()];
    for y in 0..h {
        for x in 0..w {
            out[x * h + y] = src[y * w + x];
        }
    }
    out
}

/// Applies `line` to every row, then to every column.
fn separable(
    data: &[f32],
    w: usize,
    h: usize,
    mut line: impl FnMut(&[f32], &mut [f32]),
) -> Vec<f32> {
    let mut rows = vec![0.0; data.len()];
    for (src, dst) in data.chunks(w).zip(rows.chunks_mut(w)) {
        line(src, dst);
    }
    let turned = transpose(&rows, w, h);
    let mut columns = vec![0.0; data.len()];
    for (src, dst) in turned.chunks(h).zip(columns.chunks_mut(h)) {
        line(src, dst);
    }
    transpose(&columns, h, w)
}

/// A mean over `2r + 1` samples; the edge sample repeats outwards.
fn box_line(src: &[f32], dst: &mut [f32], r: usize) {
    let n = src.len() as isize;
    let r = r as isize;
    let at = |i: isize| f64::from(src[i.clamp(0, n - 1) as usize]);
    let mut sum: f64 = (-r..=r).map(at).sum();
    let width = (2 * r + 1) as f64;
    for (i, out) in dst.iter_mut().enumerate() {
        *out = (sum / width) as f32;
        let i = i as isize;
        sum += at(i + r + 1) - at(i - r);
    }
}

/// The exact kernel for small sigmas, three box blurs beyond, whose cost does
/// not grow with sigma.
pub fn gaussian(data: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    if sigma <= 0.0 || data.is_empty() {
        return data.to_vec();
    }
    if sigma <= 4.0 {
        let r = (3.0 * sigma).ceil() as isize;
        let mut kernel: Vec<f32> = (-r..=r)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let total: f32 = kernel.iter().sum();
        kernel.iter_mut().for_each(|k| *k /= total);
        return separable(data, w, h, |src, dst| {
            let n = src.len() as isize;
            for (i, out) in dst.iter_mut().enumerate() {
                let i = i as isize;
                *out = kernel
                    .iter()
                    .enumerate()
                    .map(|(j, k)| k * src[(i + j as isize - r).clamp(0, n - 1) as usize])
                    .sum();
            }
        });
    }
    let variance = 12.0 * sigma * sigma;
    let mut low = (variance / 3.0 + 1.0).sqrt().floor() as usize;
    low -= usize::from(low % 2 == 0);
    let l = low as f32;
    let smaller = ((variance - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round() as usize;
    let mut out = data.to_vec();
    for pass in 0..3 {
        let width = if pass < smaller { low } else { low + 2 };
        out = separable(&out, w, h, |src, dst| box_line(src, dst, width / 2));
    }
    out
}

/// blur(I·M) / blur(M): pixels outside the mask do not leak into the estimate.
pub fn background(plane: &Plane, sigma: f32, mask: Option<&[bool]>) -> Vec<f32> {
    let Plane { w, h, ref data, .. } = *plane;
    let Some(mask) = mask else {
        return gaussian(data, w, h, sigma);
    };
    let inside: Vec<f32> = data
        .iter()
        .zip(mask)
        .map(|(v, &m)| if m { *v } else { 0.0 })
        .collect();
    let weight: Vec<f32> = mask.iter().map(|&m| f32::from(u8::from(m))).collect();
    let top = gaussian(&inside, w, h, sigma);
    let bottom = gaussian(&weight, w, h, sigma);
    top.iter()
        .zip(bottom)
        .zip(data)
        .map(|((t, b), v)| if b > 1e-4 { t / b } else { *v })
        .collect()
}

/// The smallest (or largest) value in a window of `len` samples.
fn extreme_line(src: &[f32], dst: &mut [f32], len: usize, smallest: bool, start: usize) {
    let n = src.len();
    let beats = |a: f32, b: f32| if smallest { a <= b } else { a >= b };
    let mut queue: VecDeque<usize> = VecDeque::new();
    let mut next = 0;
    for (i, out) in dst.iter_mut().enumerate() {
        // The window is [i - start, i - start + len), cut to the line.
        let from = i.saturating_sub(start);
        let end = (i + len - start).min(n);
        while next < end {
            while queue.back().is_some_and(|&j| beats(src[next], src[j])) {
                queue.pop_back();
            }
            queue.push_back(next);
            next += 1;
        }
        while queue.front().is_some_and(|&j| j < from) {
            queue.pop_front();
        }
        *out = src[queue[0]];
    }
}

fn open_line(src: &[f32], dst: &mut [f32], len: usize) {
    let mut eroded = vec![0.0; src.len()];
    extreme_line(src, &mut eroded, len, true, len / 2);
    // The mirrored window, so an even length does not shift the result.
    extreme_line(&eroded, dst, len, false, (len - 1) / 2);
}

/// Opening by a horizontal line: keeps only what is at least `len` wide.
pub fn open_rows(data: &[f32], w: usize, len: usize) -> Vec<f32> {
    let mut out = vec![0.0; data.len()];
    for (src, dst) in data.chunks(w).zip(out.chunks_mut(w)) {
        open_line(src, dst, len.max(1));
    }
    out
}

/// Opening by a vertical line.
pub fn open_columns(data: &[f32], w: usize, h: usize, len: usize) -> Vec<f32> {
    transpose(&open_rows(&transpose(data, w, h), h, len), h, w)
}

/// Mean of each `factor` × `factor` block.
pub fn downscale(plane: &Plane, factor: usize) -> Plane {
    let factor = factor.max(1);
    let (w, h) = (
        plane.w.div_ceil(factor).max(1),
        plane.h.div_ceil(factor).max(1),
    );
    let mut sum = vec![0.0f32; w * h];
    let mut count = vec![0.0f32; w * h];
    for y in 0..plane.h {
        for x in 0..plane.w {
            let i = (y / factor) * w + x / factor;
            sum[i] += plane.data[y * plane.w + x];
            count[i] += 1.0;
        }
    }
    let data = sum.iter().zip(count).map(|(s, c)| s / c.max(1.0)).collect();
    Plane::new(w, h, data, plane.max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_blurs_keep_the_total_and_spread_alike() {
        let (w, h) = (101, 101);
        let mut data = vec![0.0; w * h];
        data[50 * w + 50] = 10_000.0;
        for sigma in [2.0, 8.0] {
            let out = gaussian(&data, w, h, sigma);
            assert!((out.iter().sum::<f32>() - 10_000.0).abs() < 5.0);
            let spread: f32 = out
                .iter()
                .enumerate()
                .map(|(i, v)| v * ((i % w) as f32 - 50.0).powi(2))
                .sum::<f32>()
                / 10_000.0;
            assert!(
                (spread.sqrt() / sigma - 1.0).abs() < 0.1,
                "{sigma} {spread}"
            );
        }
    }

    #[test]
    fn an_opening_keeps_lines_and_removes_dots() {
        let row = [0.0, 5.0, 0.0, 3.0, 3.0, 3.0, 3.0, 0.0];
        assert_eq!(
            open_rows(&row, 8, 4),
            [0.0, 0.0, 0.0, 3.0, 3.0, 3.0, 3.0, 0.0]
        );
    }
}
