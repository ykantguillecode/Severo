//! Replicate statistics and growth fits.

use crate::stats::{mean, sd};

/// Times closer than this are the same time point.
const SAME_TIME: f64 = 1e-6;
/// Straightness asked of an automatic exponential window.
const R2_EXPONENTIAL: f64 = 0.97;
/// Share of the fastest run's rate an automatic window has to keep.
const NEAR_FASTEST: f64 = 0.95;
pub const NO_GROWTH: &str = "No growth";
pub const NO_PLATEAU: &str = "The data do not reach a plateau";

/// The replicates of one time point.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub t: f64,
    pub mean: f64,
    pub sd: Option<f64>,
    pub sem: Option<f64>,
    pub values: Vec<f64>,
}

/// `data` grouped by time, in time order.
pub fn groups(data: &[(f64, f64)]) -> Vec<Group> {
    let mut data = data.to_vec();
    data.sort_by(|a, b| a.0.total_cmp(&b.0));
    data.chunk_by(|a, b| (b.0 - a.0).abs() <= SAME_TIME)
        .map(|chunk| {
            let values: Vec<f64> = chunk.iter().map(|p| p.1).collect();
            let spread = sd(&values);
            Group {
                t: chunk[0].0,
                mean: mean(&values),
                sd: spread,
                sem: spread.map(|s| s / (values.len() as f64).sqrt()),
                values,
            }
        })
        .collect()
}

/// y = exp(intercept + mu·t).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exponential {
    pub mu: f64,
    pub intercept: f64,
    pub r2: f64,
}

impl Exponential {
    pub fn at(&self, t: f64) -> f64 {
        (self.intercept + self.mu * t).exp()
    }

    pub fn doubling_time(&self) -> f64 {
        std::f64::consts::LN_2 / self.mu
    }
}

/// Least squares of ln y on t over the positive replicates inside `window`.
pub fn exponential(data: &[(f64, f64)], window: (f64, f64)) -> Option<Exponential> {
    let points: Vec<(f64, f64)> = data
        .iter()
        .filter(|(t, v)| *v > 0.0 && *t >= window.0 - SAME_TIME && *t <= window.1 + SAME_TIME)
        .map(|(t, v)| (*t, v.ln()))
        .collect();
    if points.len() < 2 {
        return None;
    }
    let n = points.len() as f64;
    let mt = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let stt: f64 = points.iter().map(|p| (p.0 - mt).powi(2)).sum();
    let sty: f64 = points.iter().map(|p| (p.0 - mt) * (p.1 - my)).sum();
    let syy: f64 = points.iter().map(|p| (p.1 - my).powi(2)).sum();
    if stt <= 0.0 {
        return None;
    }
    let mu = sty / stt;
    let r2 = if syy > 0.0 {
        (sty * sty / (stt * syy)).min(1.0)
    } else {
        1.0
    };
    Some(Exponential {
        mu,
        intercept: my - mu * mt,
        r2,
    })
}

/// The exponential phase: of the runs that are straight on a log axis and nearly
/// as fast as the fastest one, the longest; ties go to the fastest. A run that
/// takes in lag or plateau is straight enough for R² but too slow.
// shortcut: on noisy curves one lag or plateau point can still slip in; the
// window is editable.
pub fn auto_window(data: &[(f64, f64)]) -> Option<(f64, f64)> {
    let positive: Vec<(f64, f64)> = data.iter().copied().filter(|p| p.1 > 0.0).collect();
    let groups = groups(&positive);
    // Three points of a dense plate-reader curve are only noise.
    let shortest = (groups.len() / 8).max(3);
    let mut runs: Vec<(usize, f64, (f64, f64))> = Vec::new();
    for i in 0..groups.len() {
        // Running sums, so a plate reader's hundreds of times stay quick.
        // Times and logs are taken from the first of the run to keep precision.
        let (t0, y0) = (groups[i].t, groups[i].mean.ln());
        let [mut n, mut st, mut sy, mut stt, mut sty, mut syy] = [0.0; 6];
        for (j, group) in groups.iter().enumerate().skip(i) {
            for v in &group.values {
                let (t, y) = (group.t - t0, v.ln() - y0);
                (n, st, sy) = (n + 1.0, st + t, sy + y);
                (stt, sty, syy) = (stt + t * t, sty + t * y, syy + y * y);
            }
            let (vt, c, vy) = (stt - st * st / n, sty - st * sy / n, syy - sy * sy / n);
            let len = j - i + 1;
            if len < shortest || vt <= 0.0 || vy <= 0.0 {
                continue;
            }
            let mu = c / vt;
            if c * c / (vt * vy) >= R2_EXPONENTIAL && mu > 0.0 {
                runs.push((len, mu, (groups[i].t, group.t)));
            }
        }
    }
    let fastest = runs.iter().map(|r| r.1).fold(0.0, f64::max);
    runs.into_iter()
        .filter(|r| r.1 >= NEAR_FASTEST * fastest)
        .max_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|r| r.2)
}

/// y = k / (1 + ((k - n0) / n0)·e^(-r·t)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Logistic {
    pub n0: f64,
    pub k: f64,
    pub r: f64,
}

impl Logistic {
    pub fn at(&self, t: f64) -> f64 {
        self.k / (1.0 + (self.k - self.n0) / self.n0 * (-self.r * t).exp())
    }
}

/// Levenberg-Marquardt on ln y with (ln n0, ln k, ln r).
pub fn logistic(data: &[(f64, f64)]) -> Result<Logistic, &'static str> {
    let points: Vec<(f64, f64)> = data.iter().copied().filter(|p| p.1 > 0.0).collect();
    let groups = groups(&points);
    if groups.len() < 4 {
        return Err("A logistic fit needs 4 time points");
    }
    let max = points.iter().map(|p| p.1).fold(0.0, f64::max);
    let steepest = groups
        .windows(2)
        .map(|w| (w[1].mean.ln() - w[0].mean.ln()) / (w[1].t - w[0].t))
        .fold(0.0, f64::max);
    if steepest <= 0.0 {
        return Err(NO_GROWTH);
    }
    let model = |p: [f64; 3]| Logistic {
        n0: p[0].exp(),
        k: p[1].exp(),
        r: p[2].exp(),
    };
    let residuals = |p: [f64; 3]| -> Vec<f64> {
        let m = model(p);
        points.iter().map(|(t, v)| v.ln() - m.at(*t).ln()).collect()
    };
    let cost = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();

    let mut p = [
        groups[0].mean.ln(),
        (1.05 * max).ln(),
        steepest.max(1e-6).ln(),
    ];
    let mut res = residuals(p);
    let mut error = cost(&res);
    let mut lambda = 1e-3;
    let mut converged = false;
    for _ in 0..100 {
        // Numeric Jacobian of the residuals.
        let jac: [Vec<f64>; 3] = std::array::from_fn(|i| {
            let mut moved = p;
            moved[i] += 1e-6;
            residuals(moved)
                .iter()
                .zip(&res)
                .map(|(a, b)| (a - b) / 1e-6)
                .collect()
        });
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
        let mut a: [[f64; 4]; 3] = std::array::from_fn(|i| {
            std::array::from_fn(|j| {
                if j < 3 {
                    dot(&jac[i], &jac[j])
                } else {
                    -dot(&jac[i], &res)
                }
            })
        });
        for (i, row) in a.iter_mut().enumerate() {
            row[i] += lambda * row[i].max(1e-12);
        }
        let Some(step) = solve(a) else {
            break;
        };
        let next: [f64; 3] = std::array::from_fn(|i| p[i] + step[i]);
        let next_res = residuals(next);
        let next_error = cost(&next_res);
        if next_error.is_finite() && next_error <= error {
            let small =
                error - next_error <= 1e-12 * (1.0 + error) && step.iter().all(|s| s.abs() < 1e-6);
            (p, res, error) = (next, next_res, next_error);
            lambda = (lambda / 10.0).max(1e-9);
            if small || error < 1e-20 {
                converged = true;
                break;
            }
        } else {
            lambda *= 10.0;
            // No step improves on this point any more.
            if lambda > 1e9 {
                converged = true;
                break;
            }
        }
    }
    let fit = model(p);
    if !converged || !fit.k.is_finite() || !fit.r.is_finite() || fit.k > 10.0 * max {
        return Err(NO_PLATEAU);
    }
    Ok(fit)
}

/// Gaussian elimination with pivoting on a 3×3 system with its right-hand side.
fn solve(mut a: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let pivot = (col..3).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        a.swap(col, pivot);
        if a[col][col].abs() < 1e-300 {
            return None;
        }
        for row in col + 1..3 {
            let f = a[row][col] / a[col][col];
            for k in col..4 {
                a[row][k] -= f * a[col][k];
            }
        }
    }
    let mut x = [0.0; 3];
    for row in (0..3).rev() {
        let known: f64 = (row + 1..3).map(|k| a[row][k] * x[k]).sum();
        x[row] = (a[row][3] - known) / a[row][row];
    }
    x.iter().all(|v| v.is_finite()).then_some(x)
}

/// What the results table says about one series.
#[derive(Clone, Debug)]
pub struct Summary {
    /// The exponential fit, or why there is none.
    pub exponential: Result<Exponential, &'static str>,
    pub window: Option<(f64, f64)>,
    /// The automatic window found no straight run, so all points were used.
    pub whole: bool,
    /// Population doublings from the first mean to the last.
    pub doublings: Option<f64>,
    /// Zero or negative values, left out of fits and log axes.
    pub excluded: usize,
}

pub fn summary(data: &[(f64, f64)], chosen: Option<(f64, f64)>) -> Summary {
    let groups = groups(data);
    let auto = if chosen.is_none() {
        auto_window(data)
    } else {
        None
    };
    let all = groups.first().zip(groups.last()).map(|(a, b)| (a.t, b.t));
    let window = chosen.or(auto).or(all);
    let exponential = match window.and_then(|w| exponential(data, w)) {
        Some(fit) if fit.mu > 1e-12 => Ok(fit),
        Some(_) => Err(NO_GROWTH),
        None => Err("Not enough points"),
    };
    let doublings = groups
        .first()
        .zip(groups.last())
        .filter(|(a, b)| groups.len() > 1 && a.mean > 0.0 && b.mean > 0.0)
        .map(|(a, b)| (b.mean / a.mean).log2());
    Summary {
        exponential,
        window,
        whole: chosen.is_none() && auto.is_none() && groups.len() > 1,
        doublings,
        excluded: data.iter().filter(|p| p.1 <= 0.0).count(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doubling(hours: f64, t: f64) -> f64 {
        1e5 * 2f64.powf(t / hours)
    }

    #[test]
    fn a_doubling_culture_gives_its_doubling_time() {
        let data: Vec<(f64, f64)> = (0..6)
            .map(|i| f64::from(i) * 12.0)
            .map(|t| (t, doubling(20.0, t)))
            .collect();
        let s = summary(&data, None);
        let fit = s.exponential.unwrap();
        assert!((fit.doubling_time() - 20.0).abs() < 1e-9);
        assert!((fit.r2 - 1.0).abs() < 1e-9);
        assert!((s.doublings.unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(s.window, Some((0.0, 60.0)));
    }

    #[test]
    fn flat_and_falling_series_report_no_growth() {
        for data in [
            [(0.0, 5.0), (24.0, 5.0), (48.0, 5.0)],
            [(0.0, 50.0), (24.0, 20.0), (48.0, 8.0)],
        ] {
            let s = summary(&data, None);
            assert_eq!(s.exponential, Err(NO_GROWTH));
            assert!(s.whole);
        }
    }

    #[test]
    fn a_logistic_curve_gives_back_its_capacity_and_rate() {
        let truth = Logistic {
            n0: 5e4,
            k: 2e6,
            r: 0.09,
        };
        let data: Vec<(f64, f64)> = (0..11)
            .map(|i| f64::from(i) * 12.0)
            .map(|t| (t, truth.at(t)))
            .collect();
        let fit = logistic(&data).unwrap();
        assert!((fit.k / truth.k - 1.0).abs() < 0.01, "{fit:?}");
        assert!((fit.r / truth.r - 1.0).abs() < 0.01, "{fit:?}");
        let exponential: Vec<(f64, f64)> = (0..6)
            .map(|i| (f64::from(i), doubling(2.0, f64::from(i))))
            .collect();
        assert_eq!(logistic(&exponential), Err(NO_PLATEAU));
    }

    #[test]
    fn the_automatic_window_drops_the_lag_and_the_plateau() {
        let values = [
            1.0, 1.0, 1.0, 4.0, 16.0, 64.0, 256.0, 1024.0, 1024.0, 1024.0,
        ];
        let data: Vec<(f64, f64)> = values
            .iter()
            .enumerate()
            .map(|(i, v)| (i as f64 * 10.0, *v))
            .collect();
        let (from, to) = auto_window(&data).unwrap();
        assert!(from >= 10.0 && to <= 80.0, "{from} {to}");
        let fit = exponential(&data, (from, to)).unwrap();
        // The straightness asked for lets one flat point in on each side.
        assert!((4.9..6.1).contains(&fit.doubling_time()), "{fit:?}");
    }

    /// Lag to 24 h, doubling every 20 h to 104 h, then flat; 7 % noise.
    #[test]
    fn a_noisy_culture_is_fitted_over_its_exponential_phase_only() {
        for (step, end) in [(12.0, 156.0), (0.5, 156.0)] {
            let mut seed = 1u64;
            let mut noise = move || {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                1.0 + 0.14 * ((seed >> 33) as f64 / f64::from(u32::MAX >> 1) - 0.5)
            };
            let data: Vec<(f64, f64)> = (0..=(end / step) as u32)
                .map(|i| f64::from(i) * step)
                .flat_map(|t| [t; 3])
                .map(|t| (t, doubling(20.0, t.clamp(24.0, 104.0) - 24.0) * noise()))
                .collect();
            let (from, to) = auto_window(&data).unwrap();
            let fit = exponential(&data, (from, to)).unwrap();
            assert!(from >= 12.0 && to <= 120.0, "{step}: {from} {to}");
            assert!(
                (fit.doubling_time() / 20.0 - 1.0).abs() < 0.1,
                "{step}: {from} {to} {}",
                fit.doubling_time()
            );
        }
    }

    #[test]
    fn replicates_give_mean_sd_and_sem() {
        let g = groups(&[(24.0, 12.0), (0.0, 1.0), (24.0, 10.0), (24.0, 14.0)]);
        assert_eq!(g.len(), 2);
        assert_eq!(
            (g[1].mean, g[1].sd, g[1].values.len()),
            (12.0, Some(2.0), 3)
        );
        assert!((g[1].sem.unwrap() - 2.0 / 3f64.sqrt()).abs() < 1e-12);
        assert_eq!(g[0].sd, None);
    }
}
