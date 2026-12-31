//! Masks to objects: holes, distances, splitting what touches, measuring.

/// Background that does not reach the border becomes foreground.
pub fn fill_holes(mask: &mut [bool], w: usize, h: usize) {
    let mut outside = vec![false; mask.len()];
    let mut stack: Vec<usize> = Vec::new();
    let border = (0..w)
        .flat_map(|x| [x, (h - 1) * w + x])
        .chain((0..h).flat_map(|y| [y * w, y * w + w - 1]));
    for i in border {
        if !mask[i] && !outside[i] {
            outside[i] = true;
            stack.push(i);
        }
    }
    while let Some(i) = stack.pop() {
        let (x, y) = (i % w, i / w);
        let next = [
            (x > 0).then(|| i - 1),
            (x + 1 < w).then(|| i + 1),
            (y > 0).then(|| i - w),
            (y + 1 < h).then(|| i + w),
        ];
        for j in next.into_iter().flatten() {
            if !mask[j] && !outside[j] {
                outside[j] = true;
                stack.push(j);
            }
        }
    }
    for (m, out) in mask.iter_mut().zip(outside) {
        *m = !out;
    }
}

/// Felzenszwalb and Huttenlocher: the lower envelope of parabolas.
fn distance_line(f: &[f64], out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let n = f.len();
    let mut k = 0;
    v[0] = 0;
    z[0] = f64::NEG_INFINITY;
    z[1] = f64::INFINITY;
    for q in 1..n {
        let cross =
            |p: usize| ((f[q] + (q * q) as f64) - (f[p] + (p * p) as f64)) / (2 * q - 2 * p) as f64;
        let mut s = cross(v[k]);
        while s <= z[k] {
            k -= 1;
            s = cross(v[k]);
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = f64::INFINITY;
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f64 {
            k += 1;
        }
        let d = q as f64 - v[k] as f64;
        *o = d * d + f[v[k]];
    }
}

/// Euclidean distance from each foreground pixel to the nearest background one.
/// The image border is not background: a cut object stays one object.
pub fn distance(mask: &[bool], w: usize, h: usize) -> Vec<f32> {
    // Larger than any squared distance inside the image, and finite.
    let far = ((w * w + h * h) * 4) as f64;
    let mut grid: Vec<f64> = mask.iter().map(|&m| if m { far } else { 0.0 }).collect();
    let n = w.max(h);
    let (mut f, mut out) = (vec![0.0; n], vec![0.0; n]);
    let (mut v, mut z) = (vec![0; n], vec![0.0; n + 1]);
    for x in 0..w {
        for y in 0..h {
            f[y] = grid[y * w + x];
        }
        distance_line(&f[..h], &mut out[..h], &mut v, &mut z);
        for y in 0..h {
            grid[y * w + x] = out[y];
        }
    }
    for row in grid.chunks_mut(w) {
        f[..w].copy_from_slice(row);
        distance_line(&f[..w], row, &mut v, &mut z);
    }
    grid.into_iter().map(|d| d.sqrt() as f32).collect()
}

fn root(parent: &mut [u32], mut i: u32) -> u32 {
    while parent[i as usize] != i {
        parent[i as usize] = parent[parent[i as usize] as usize];
        i = parent[i as usize];
    }
    i
}

fn neighbours(i: usize, w: usize, h: usize) -> impl Iterator<Item = usize> {
    let (x, y) = ((i % w) as isize, (i / w) as isize);
    [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .filter_map(move |(dx, dy)| {
        let (x, y) = (x + dx, y + dy);
        (x >= 0 && y >= 0 && x < w as isize && y < h as isize)
            .then(|| (y * w as isize + x) as usize)
    })
}

/// Labels the objects of `mask` from 1, cutting those that touch: ImageJ's
/// "Watershed" on the distance map, in one pass from the peaks down. Two basins
/// merge when the lower peak rises less than `tolerance` above where they meet.
pub fn split_touching(mask: &[bool], w: usize, h: usize, tolerance: f32) -> Vec<u32> {
    let distance = distance(mask, w, h);
    let mut order: Vec<usize> = (0..mask.len()).filter(|&i| mask[i]).collect();
    order.sort_by(|&a, &b| distance[b].total_cmp(&distance[a]).then(a.cmp(&b)));

    let mut labels = vec![0u32; mask.len()];
    let mut parent = vec![0u32];
    let mut peak = vec![0.0f32];
    for i in order {
        let height = distance[i];
        let mut near = [0u32; 8];
        let mut count = 0;
        // The basin of the steepest way up: it keeps the cut on the neck.
        let (mut uphill, mut steepest) = (0, f32::NEG_INFINITY);
        for j in neighbours(i, w, h) {
            if labels[j] == 0 {
                continue;
            }
            let r = root(&mut parent, labels[j]);
            if !near[..count].contains(&r) {
                near[count] = r;
                count += 1;
            }
            let diagonal = j % w != i % w && j / w != i / w;
            let step = if diagonal {
                std::f32::consts::SQRT_2
            } else {
                1.0
            };
            let slope = (distance[j] - height) / step;
            if slope > steepest {
                (uphill, steepest) = (r, slope);
            }
        }
        if count == 0 {
            labels[i] = parent.len() as u32;
            parent.push(labels[i]);
            peak.push(height);
            continue;
        }
        let highest = near[..count]
            .iter()
            .copied()
            .max_by(|&a, &b| {
                peak[a as usize]
                    .total_cmp(&peak[b as usize])
                    .then(b.cmp(&a))
            })
            .unwrap_or(uphill);
        for &other in &near[..count] {
            if other != highest && peak[other as usize] - height < tolerance {
                parent[other as usize] = highest;
            }
        }
        labels[i] = root(&mut parent, uphill);
    }
    for label in &mut labels {
        if *label != 0 {
            *label = root(&mut parent, *label);
        }
    }
    labels
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    pub area: f32,
    pub x: f32,
    pub y: f32,
    /// 4πA / P², 1 for a disc.
    pub circularity: f32,
    pub touches_edge: bool,
}

/// One entry per label present, in label order.
pub fn objects(labels: &[u32], w: usize, h: usize) -> Vec<Object> {
    let count = labels.iter().copied().max().unwrap_or(0) as usize + 1;
    // Area, sum of x, sum of y, exposed pixel sides.
    let mut sums = vec![[0.0f64; 4]; count];
    let mut edge = vec![false; count];
    for (i, &label) in labels.iter().enumerate() {
        if label == 0 {
            continue;
        }
        let (x, y) = (i % w, i / w);
        let s = &mut sums[label as usize];
        s[0] += 1.0;
        s[1] += x as f64 + 0.5;
        s[2] += y as f64 + 0.5;
        let sides = [
            x == 0 || labels[i - 1] != label,
            x + 1 == w || labels[i + 1] != label,
            y == 0 || labels[i - w] != label,
            y + 1 == h || labels[i + w] != label,
        ];
        s[3] += sides.iter().filter(|&&s| s).count() as f64;
        edge[label as usize] |= x == 0 || y == 0 || x + 1 == w || y + 1 == h;
    }
    sums.into_iter()
        .zip(edge)
        .filter(|(s, _)| s[0] > 0.0)
        .map(|([area, x, y, sides], touches_edge)| {
            // A curve crosses π/4 as much length as the pixel sides along it.
            let perimeter = sides * std::f64::consts::FRAC_PI_4;
            Object {
                area: area as f32,
                x: (x / area) as f32,
                y: (y / area) as f32,
                circularity: (4.0 * std::f64::consts::PI * area / (perimeter * perimeter)).min(1.0)
                    as f32,
                touches_edge,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_distance_transform_matches_brute_force() {
        let (w, h) = (32, 32);
        let mut seed = 7u32;
        let mask: Vec<bool> = (0..w * h)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) > 30
            })
            .collect();
        let fast = distance(&mask, w, h);
        for (i, &found) in fast.iter().enumerate() {
            let brute = (0..w * h)
                .filter(|&j| !mask[j])
                .map(|j| {
                    let dx = (i % w) as f32 - (j % w) as f32;
                    let dy = (i / w) as f32 - (j / w) as f32;
                    (dx * dx + dy * dy).sqrt()
                })
                .fold(f32::INFINITY, f32::min);
            assert!((found - brute).abs() < 1e-4, "{i}: {found} {brute}");
        }
    }

    #[test]
    fn holes_are_filled_and_two_overlapping_discs_are_two() {
        let (w, h) = (60, 30);
        let mut mask: Vec<bool> = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                let disc = |cx: f32| (x - cx).powi(2) + (y - 15.0).powi(2) <= 121.0;
                (disc(20.0) || disc(39.0)) && !(x == 20.0 && y == 15.0)
            })
            .collect();
        fill_holes(&mut mask, w, h);
        assert!(mask[15 * w + 20]);
        let found = objects(&split_touching(&mask, w, h, 0.5), w, h);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().all(|o| o.circularity > 0.9 && !o.touches_edge));
    }
}
