//! Hemocytometer counts.
// shortcut: improved Neubauer only; add a chamber factor if someone uses Fuchs-Rosenthal.

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::format::or_unnamed;
use crate::lab::Id;

/// One large 1 mm² square. At 0.1 mm deep it holds 1e-4 mL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SquareCount {
    pub live: u32,
    pub dead: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CellCount {
    pub id: Id,
    pub at: DateTime<Local>,
    pub sample: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub culture_id: Option<Id>,
    pub squares: Vec<SquareCount>,
    /// Total factor, trypan blue included.
    pub dilution: f64,
    /// Volume of the suspension the sample was taken from.
    pub volume_ml: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_id: Option<Id>,
    pub notes: String,
}

impl Default for CellCount {
    fn default() -> Self {
        Self {
            id: 0,
            at: Local::now(),
            sample: String::new(),
            culture_id: None,
            squares: vec![SquareCount::default(); 4],
            dilution: 2.0,
            volume_ml: 1.0,
            image_id: None,
            notes: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CountResult {
    pub live_per_ml: f64,
    pub total_per_ml: f64,
    pub total_live: f64,
    /// Percent; `None` when nothing was counted.
    pub viability: Option<f64>,
    /// Counting error, percent; `None` when nothing was counted.
    pub error_percent: Option<f64>,
    pub warnings: Vec<&'static str>,
}

impl CellCount {
    pub fn display_name(&self) -> &str {
        or_unnamed(&self.sample, "Unnamed sample")
    }

    /// `None` with no squares, or a dilution or volume that is not above zero.
    pub fn result(&self) -> Option<CountResult> {
        let usable = |v: f64| v.is_finite() && v > 0.0;
        if self.squares.is_empty() || !usable(self.dilution) || !usable(self.volume_ml) {
            return None;
        }
        let n = self.squares.len() as f64;
        let live: f64 = self.squares.iter().map(|s| f64::from(s.live)).sum();
        let dead: f64 = self.squares.iter().map(|s| f64::from(s.dead)).sum();
        let counted = live + dead;
        let per_ml = |cells: f64| cells / n * 1e4 * self.dilution;
        let viability = (counted > 0.0).then_some(100.0 * live / counted);
        let mut warnings = Vec::new();
        if counted < 100.0 {
            warnings.push("Fewer than 100 cells counted: the error is above 10 %.");
        }
        if counted / n > 100.0 {
            warnings.push("Over 100 cells per square: dilute and count again.");
        }
        if viability.is_some_and(|v| v < 80.0) {
            warnings.push("Viability is below 80 %.");
        }
        Some(CountResult {
            live_per_ml: per_ml(live),
            total_per_ml: per_ml(counted),
            total_live: per_ml(live) * self.volume_ml,
            viability,
            error_percent: (counted > 0.0).then(|| 100.0 / counted.sqrt()),
            warnings,
        })
    }

    /// The count and its result, to paste elsewhere.
    pub fn to_text(&self) -> String {
        let squares: Vec<String> = self
            .squares
            .iter()
            .map(|s| format!("{}/{}", s.live, s.dead))
            .collect();
        let mut text = format!(
            "{} — {}\nSquares (live/dead): {}\nDilution: {} · Volume: {} mL",
            self.display_name(),
            self.at.format("%d %b %Y, %H:%M"),
            squares.join(", "),
            self.dilution,
            self.volume_ml,
        );
        if let Some(r) = self.result() {
            text.push_str(&format!(
                "\nLive cells/mL: {:.0}\nTotal cells/mL: {:.0}\nTotal live cells: {:.0}",
                r.live_per_ml, r.total_per_ml, r.total_live
            ));
            if let Some(v) = r.viability {
                text.push_str(&format!("\nViability: {v:.1} %"));
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(live: &[u32], dead: u32) -> CellCount {
        let mut squares: Vec<SquareCount> = live
            .iter()
            .map(|&live| SquareCount { live, dead: 0 })
            .collect();
        if let Some(first) = squares.first_mut() {
            first.dead = dead;
        }
        CellCount {
            squares,
            volume_ml: 10.0,
            ..CellCount::default()
        }
    }

    #[test]
    fn a_neubauer_count_gives_concentration_total_and_viability() {
        let r = count(&[50, 52, 48, 50], 10).result().unwrap();
        assert_eq!((r.live_per_ml, r.total_live), (1.0e6, 1.0e7));
        assert_eq!(r.total_per_ml, 1.05e6);
        assert_eq!(format!("{:.1}", r.viability.unwrap()), "95.2");
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    }

    #[test]
    fn empty_and_zero_inputs_give_none_not_nan() {
        assert!(count(&[], 0).result().is_none());
        for (dilution, volume_ml) in [(0.0, 1.0), (2.0, 0.0), (f64::NAN, 1.0), (2.0, -1.0)] {
            let bad = CellCount {
                dilution,
                volume_ml,
                ..count(&[10], 0)
            };
            assert!(bad.result().is_none(), "{dilution} {volume_ml}");
        }
        let r = count(&[0, 0], 0).result().unwrap();
        assert_eq!(
            (r.live_per_ml, r.viability, r.error_percent),
            (0.0, None, None)
        );
    }
}
