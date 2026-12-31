//! A growth experiment: series of (time, value) points and how to draw them.

use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::format::{or_unnamed, today};
use crate::lab::{Id, Lab};

/// Okabe-Ito, safe for colour-blind readers; black last so it is rarely needed.
pub const COLOURS: [[u8; 3]; 8] = [
    [0x00, 0x72, 0xb2],
    [0xd5, 0x5e, 0x00],
    [0x00, 0x9e, 0x73],
    [0xcc, 0x79, 0xa7],
    [0xe6, 0x9f, 0x00],
    [0x56, 0xb4, 0xe9],
    [0xf0, 0xe4, 0x42],
    [0x00, 0x00, 0x00],
];

/// Points with equal hours are replicates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowthPoint {
    pub hours: f64,
    pub value: f64,
    /// A linked cell count; while set it gives the hours and the value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub count_id: Option<Id>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowthSeries {
    pub id: Id,
    pub name: String,
    pub colour: [u8; 3],
    pub points: Vec<GrowthPoint>,
    /// Hours used by the exponential fit; `None` picks them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<(f64, f64)>,
}

impl GrowthSeries {
    pub fn display_name(&self) -> &str {
        or_unnamed(&self.name, "Unnamed series")
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    #[default]
    CellsPerMl,
    TotalCells,
    Od600,
    Confluency,
    Other,
}

impl Quantity {
    pub const ALL: [Self; 5] = [
        Self::CellsPerMl,
        Self::TotalCells,
        Self::Od600,
        Self::Confluency,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CellsPerMl => "Cells per mL",
            Self::TotalCells => "Total cells",
            Self::Od600 => "OD600",
            Self::Confluency => "Confluency (%)",
            Self::Other => "Value",
        }
    }

    /// Whether a cell count can give this quantity.
    pub fn from_counts(self) -> bool {
        matches!(self, Self::CellsPerMl | Self::TotalCells)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scale {
    Linear,
    #[default]
    Log10,
    Log2,
}

impl Scale {
    pub fn is_log(self) -> bool {
        self != Self::Linear
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    None,
    #[default]
    Sd,
    Sem,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    #[default]
    None,
    Exponential,
    Logistic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Legend {
    #[default]
    Right,
    Top,
    None,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FigureStyle {
    pub title: String,
    /// Blank labels are written automatically.
    pub x_label: String,
    pub y_label: String,
    pub days: bool,
    pub y_scale: Scale,
    /// Each series divided by its first mean.
    pub normalise: bool,
    /// In the units of the axis: hours or days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x_range: Option<(f64, f64)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_range: Option<(f64, f64)>,
    pub error: ErrorKind,
    /// A ribbon instead of whiskers.
    pub band: bool,
    pub line: bool,
    pub markers: bool,
    pub raw_points: bool,
    pub fit: Fit,
    pub line_width: f32,
    pub marker_size: f32,
    pub font_size: f32,
    pub grid: bool,
    pub legend: Legend,
    pub width_pt: f32,
    pub height_pt: f32,
}

impl Default for FigureStyle {
    fn default() -> Self {
        Self {
            title: String::new(),
            x_label: String::new(),
            y_label: String::new(),
            days: false,
            y_scale: Scale::Log10,
            normalise: false,
            x_range: None,
            y_range: None,
            error: ErrorKind::Sd,
            band: false,
            line: true,
            markers: true,
            raw_points: false,
            fit: Fit::None,
            line_width: 1.8,
            marker_size: 6.0,
            font_size: 10.0,
            grid: true,
            legend: Legend::Right,
            width_pt: 480.0,
            height_pt: 320.0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct GrowthCurve {
    pub id: Id,
    pub name: String,
    pub date: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_id: Option<Id>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub culture_id: Option<Id>,
    pub notes: String,
    /// Time zero for linked counts; `None` takes the first of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<DateTime<Local>>,
    pub quantity: Quantity,
    pub series: Vec<GrowthSeries>,
    pub style: FigureStyle,
}

impl Default for GrowthCurve {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            date: today(),
            note_id: None,
            culture_id: None,
            notes: String::new(),
            start: None,
            quantity: Quantity::default(),
            series: Vec::new(),
            style: FigureStyle::default(),
        }
    }
}

impl GrowthCurve {
    pub fn display_name(&self) -> &str {
        or_unnamed(&self.name, "Unnamed experiment")
    }

    /// [`Self::start`], or the time of the first linked count.
    pub fn time_zero(&self, lab: &Lab) -> Option<DateTime<Local>> {
        self.start.or_else(|| {
            self.series
                .iter()
                .flat_map(|s| &s.points)
                .filter_map(|p| lab.count(p.count_id?))
                .map(|c| c.at)
                .min()
        })
    }

    /// Hours and value of a point, read from its count while it is linked.
    pub fn resolve(
        &self,
        point: &GrowthPoint,
        lab: &Lab,
        zero: Option<DateTime<Local>>,
    ) -> (f64, f64) {
        let stored = (point.hours, point.value);
        let Some(count) = point.count_id.and_then(|id| lab.count(id)) else {
            return stored;
        };
        let hours = zero.map_or(point.hours, |zero| {
            (count.at - zero).num_seconds() as f64 / 3600.0
        });
        let value = count.result().and_then(|r| match self.quantity {
            Quantity::CellsPerMl => Some(r.live_per_ml),
            Quantity::TotalCells => Some(r.total_live),
            _ => None,
        });
        (hours, value.unwrap_or(point.value))
    }

    /// The (hours, value) pairs of a series, finite ones, in time order.
    pub fn data(&self, series: &GrowthSeries, lab: &Lab) -> Vec<(f64, f64)> {
        let zero = self.time_zero(lab);
        let mut data: Vec<(f64, f64)> = series
            .points
            .iter()
            .map(|p| self.resolve(p, lab, zero))
            .filter(|(t, v)| t.is_finite() && v.is_finite())
            .collect();
        data.sort_by(|a, b| a.0.total_cmp(&b.0));
        data
    }
}
