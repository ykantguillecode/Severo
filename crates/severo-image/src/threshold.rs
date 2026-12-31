//! Where to cut between background and objects.

const BINS: usize = 256;

fn histogram(values: &[f32]) -> Option<([f64; BINS], f32, f32)> {
    let (lo, hi) = values
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &v| {
            (lo.min(v), hi.max(v))
        });
    if hi <= lo || !(hi - lo).is_finite() {
        return None;
    }
    let step = (hi - lo) / BINS as f32;
    let mut bins = [0.0; BINS];
    for &v in values {
        bins[(((v - lo) / step) as usize).min(BINS - 1)] += 1.0;
    }
    Some((bins, lo, step))
}

/// Otsu: the cut with the largest variance between the two sides. Values
/// above the result are foreground; for flat data that is none of them.
pub fn otsu(values: &[f32]) -> f32 {
    let Some((bins, lo, step)) = histogram(values) else {
        return values.first().copied().unwrap_or(0.0);
    };
    let total: f64 = bins.iter().sum();
    let sum: f64 = bins.iter().enumerate().map(|(i, n)| i as f64 * n).sum();
    let (mut below, mut below_sum) = (0.0, 0.0);
    let (mut best, mut first, mut last) = (0.0, 0, 0);
    for (i, n) in bins.iter().enumerate() {
        below += n;
        below_sum += i as f64 * n;
        let above = total - below;
        if below == 0.0 || above == 0.0 {
            continue;
        }
        let between = below * above * (below_sum / below - (sum - below_sum) / above).powi(2);
        // Across an empty gap every cut is equal: take the middle.
        if between > best * (1.0 + 1e-12) {
            (best, first, last) = (between, i, i);
        } else if between >= best * (1.0 - 1e-12) {
            last = i;
        }
    }
    lo + step * ((first + last) as f32 / 2.0 + 1.0)
}

/// Triangle: the bin farthest below the line from the histogram peak to the end
/// of its longer tail. Suits a few bright objects on a large background.
pub fn triangle(values: &[f32]) -> f32 {
    let Some((bins, lo, step)) = histogram(values) else {
        return values.first().copied().unwrap_or(0.0);
    };
    let peak = (0..BINS)
        .max_by(|&a, &b| bins[a].total_cmp(&bins[b]))
        .unwrap_or(0);
    let first = bins.iter().position(|&n| n > 0.0).unwrap_or(0);
    let last = bins.iter().rposition(|&n| n > 0.0).unwrap_or(BINS - 1);
    let end = if last - peak >= peak - first {
        last
    } else {
        first
    };
    let (from, to) = (peak.min(end), peak.max(end));
    let (dx, dy) = (end as f64 - peak as f64, bins[end] - bins[peak]);
    let best = (from..=to)
        .max_by(|&a, &b| {
            let gap =
                |i: usize| (dy * (i as f64 - peak as f64) - dx * (bins[i] - bins[peak])).abs();
            gap(a).total_cmp(&gap(b))
        })
        .unwrap_or(peak);
    lo + step * (best as f32 + 1.0)
}

pub fn median(values: &mut [f32]) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    let middle = values.len() / 2;
    *values.select_nth_unstable_by(middle, f32::total_cmp).1
}

/// The median and the standard deviation estimated from the median absolute
/// deviation, which objects covering less than half the image barely move.
pub fn median_and_spread(values: &[f32]) -> (f32, f32) {
    let mut values = values.to_vec();
    let middle = median(&mut values);
    values.iter_mut().for_each(|v| *v = (*v - middle).abs());
    (middle, 1.4826 * median(&mut values))
}

/// Black and white points that saturate 0.35 % of the pixels, half at each end.
pub fn auto_contrast(values: &[f32]) -> (f32, f32) {
    if values.is_empty() {
        return (0.0, 1.0);
    }
    let mut values = values.to_vec();
    let skip = ((values.len() - 1) as f64 * 0.00175).round() as usize;
    let last = values.len() - 1 - skip;
    let lo = *values.select_nth_unstable_by(skip, f32::total_cmp).1;
    let hi = *values.select_nth_unstable_by(last, f32::total_cmp).1;
    (lo, if hi > lo { hi } else { lo + 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn otsu_and_triangle_cut_between_two_peaks() {
        let mut values = vec![10.0; 900];
        values.extend([12.0; 100]);
        values.extend([8.0; 100]);
        values.extend([200.0; 80]);
        assert!((12.0..200.0).contains(&otsu(&values)));
        // Triangle hugs the foot of the background peak.
        assert!((10.0..200.0).contains(&triangle(&values)));
        assert_eq!(values.iter().filter(|&&v| v > otsu(&values)).count(), 80);
        assert_eq!(otsu(&[5.0; 4]), 5.0);
        assert_eq!(median_and_spread(&values).0, 10.0);
    }
}
