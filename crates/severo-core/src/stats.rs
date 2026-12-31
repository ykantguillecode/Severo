//! Mean and spread, shared by qPCR and growth curves.

pub(crate) fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

/// Sample standard deviation (n-1); `None` below two values.
pub(crate) fn sd(v: &[f64]) -> Option<f64> {
    if v.len() < 2 {
        return None;
    }
    let m = mean(v);
    let squares: f64 = v.iter().map(|x| (x - m).powi(2)).sum();
    Some((squares / (v.len() - 1) as f64).sqrt())
}
