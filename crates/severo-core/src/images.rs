//! Microscope and plate images: channels, regions and the marks on them.

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::format::{or_unnamed, today};
use crate::lab::Id;
use crate::notebook::model::Attachment;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    #[default]
    Fluorescence,
    Histology,
    Colonies,
    Hemocytometer,
}

impl Purpose {
    pub const ALL: [Self; 4] = [
        Self::Fluorescence,
        Self::Histology,
        Self::Colonies,
        Self::Hemocytometer,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Fluorescence => "Fluorescence",
            Self::Histology => "Histology",
            Self::Colonies => "Colonies",
            Self::Hemocytometer => "Hemocytometer",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Otsu,
    Triangle,
    Manual,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Polarity {
    #[default]
    Auto,
    Lighter,
    Darker,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stain {
    #[default]
    HDab,
    He,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub file: Attachment,
    /// Which plane of a multi-page file.
    pub page: u16,
    pub name: String,
    pub colour: [u8; 3],
    /// Black and white points, in the file's units.
    pub lo: f32,
    pub hi: f32,
    pub gamma: f32,
    pub visible: bool,
    pub dx: i32,
    pub dy: i32,
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            file: Attachment {
                file: String::new(),
                name: String::new(),
            },
            page: 0,
            name: String::new(),
            colour: [255, 255, 255],
            lo: 0.0,
            hi: 255.0,
            gamma: 1.0,
            visible: true,
            dx: 0,
            dy: 0,
        }
    }
}

/// A region in image pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Roi {
    pub ellipse: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Measured as background, never counted in.
    pub background: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DetectSettings {
    /// The channel counted on.
    pub channel: usize,
    /// Of one object, pixels.
    pub diameter: f32,
    pub method: Method,
    pub manual: f32,
    pub sensitivity: f32,
    pub polarity: Polarity,
    /// Pixels; 0 is automatic.
    pub min_area: f32,
    pub max_area: f32,
    /// Leave out objects that touch the edge.
    pub edges: bool,
    pub stain: Stain,
    pub positive_channel: Option<usize>,
    pub positive_above: f32,
}

/// Optical density above which a nucleus counts as DAB positive.
pub const DAB_POSITIVE: f32 = 0.15;

impl Default for DetectSettings {
    fn default() -> Self {
        Self {
            channel: 0,
            diameter: 30.0,
            method: Method::Otsu,
            manual: 128.0,
            sensitivity: 5.0,
            polarity: Polarity::Auto,
            min_area: 0.0,
            max_area: 0.0,
            edges: false,
            stain: Stain::HDab,
            positive_channel: None,
            positive_above: DAB_POSITIVE,
        }
    }
}

/// One counted object. `class` 1 is dead or positive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub r: f32,
    pub class: u8,
    pub manual: bool,
}

/// Marks as one line, `x,y,r,class[m];…`: autosave rewrites the whole pretty
/// printed file, and thousands of objects would fill it.
mod codec {
    use super::Mark;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::fmt::Write;

    pub fn serialize<S: Serializer>(marks: &[Mark], s: S) -> Result<S::Ok, S::Error> {
        let mut out = String::new();
        for (i, m) in marks.iter().enumerate() {
            let sep = if i == 0 { "" } else { ";" };
            let manual = if m.manual { "m" } else { "" };
            let _ = write!(
                out,
                "{sep}{:.1},{:.1},{:.1},{}{manual}",
                m.x, m.y, m.r, m.class
            );
        }
        s.serialize_str(&out)
    }

    fn parse(text: &str) -> Option<Mark> {
        let mut parts = text.split(',');
        let mut number = || parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
        let (x, y, r) = (number()?, number()?, number()?);
        let last = parts.next()?;
        let class = last.strip_suffix('m');
        Some(Mark {
            x,
            y,
            r,
            class: class.unwrap_or(last).parse().ok()?,
            manual: class.is_some(),
        })
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Mark>, D::Error> {
        String::deserialize(d)?
            .split(';')
            .filter(|t| !t.is_empty())
            .map(|t| parse(t).ok_or_else(|| D::Error::custom(format!("bad mark {t:?}"))))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageRecord {
    pub id: Id,
    pub name: String,
    pub date: NaiveDate,
    pub purpose: Purpose,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_id: Option<Id>,
    pub channels: Vec<Channel>,
    pub rois: Vec<Roi>,
    pub detect: DetectSettings,
    #[serde(with = "codec")]
    pub marks: Vec<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub um_per_px: Option<f64>,
    pub scale_bar_um: f64,
    /// As a fraction of the original suspension, e.g. 1e-6.
    pub plate_dilution: f64,
    pub plated_ml: f64,
    pub notes: String,
}

impl Default for ImageRecord {
    fn default() -> Self {
        Self {
            id: 0,
            name: String::new(),
            date: today(),
            purpose: Purpose::default(),
            note_id: None,
            channels: Vec::new(),
            rois: Vec::new(),
            detect: DetectSettings::default(),
            marks: Vec::new(),
            um_per_px: None,
            scale_bar_um: 50.0,
            plate_dilution: 1.0,
            plated_ml: 0.1,
            notes: String::new(),
        }
    }
}

impl ImageRecord {
    pub fn display_name(&self) -> &str {
        or_unnamed(&self.name, "Unnamed image")
    }

    /// Typed "nan" or "inf" would be saved as `null` and no longer load.
    pub fn sanitize(&mut self) {
        let fix = |v: &mut f32, to: f32| {
            if !v.is_finite() {
                *v = to;
            }
        };
        for c in &mut self.channels {
            fix(&mut c.lo, 0.0);
            fix(&mut c.hi, 255.0);
            fix(&mut c.gamma, 1.0);
        }
        let d = &mut self.detect;
        let default = DetectSettings::default();
        fix(&mut d.diameter, default.diameter);
        fix(&mut d.manual, default.manual);
        fix(&mut d.sensitivity, default.sensitivity);
        fix(&mut d.min_area, 0.0);
        fix(&mut d.max_area, 0.0);
        fix(&mut d.positive_above, default.positive_above);
        self.um_per_px = self.um_per_px.filter(|v| v.is_finite() && *v > 0.0);
        for (v, to) in [
            (&mut self.scale_bar_um, 50.0),
            (&mut self.plate_dilution, 1.0),
            (&mut self.plated_ml, 0.1),
        ] {
            if !v.is_finite() {
                *v = to;
            }
        }
    }
}

/// Colony forming units per mL of the original suspension.
pub fn cfu_per_ml(colonies: usize, plated_ml: f64, dilution: f64) -> Option<f64> {
    let volume = plated_ml * dilution;
    (volume.is_finite() && volume > 0.0).then_some(colonies as f64 / volume)
}

/// The colour a file name suggests, or else the first one not yet used.
pub fn guess_colour(name: &str, used: &[[u8; 3]]) -> [u8; 3] {
    const BLUE: [u8; 3] = [0, 0, 255];
    const GREEN: [u8; 3] = [0, 255, 0];
    const RED: [u8; 3] = [255, 0, 0];
    const MAGENTA: [u8; 3] = [255, 0, 255];
    let name = name.to_lowercase();
    let known: [(&[&str], [u8; 3]); 4] = [
        (&["dapi", "hoechst"], BLUE),
        (&["gfp", "fitc", "488"], GREEN),
        (&["tritc", "cy3", "555", "568", "594", "mcherry"], RED),
        (&["cy5", "647"], MAGENTA),
    ];
    if let Some((_, colour)) = known
        .iter()
        .find(|(keys, _)| keys.iter().any(|k| name.contains(k)))
    {
        return *colour;
    }
    [BLUE, GREEN, RED, MAGENTA, [255, 255, 255]]
        .into_iter()
        .find(|c| !used.contains(c))
        .unwrap_or([255, 255, 255])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_round_trip_on_one_line() {
        let mut record = ImageRecord {
            marks: (0u16..5000)
                .map(|i| Mark {
                    x: f32::from(i) + 0.5,
                    y: 2.5,
                    r: 15.0,
                    class: u8::from(i % 3 == 0),
                    manual: i % 7 == 0,
                })
                .collect(),
            ..ImageRecord::default()
        };
        let json = serde_json::to_string_pretty(&record).unwrap();
        assert!(json.lines().count() < 40, "{}", json.lines().count());
        let back: ImageRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(back, record);

        record.marks.clear();
        record.detect.diameter = f32::NAN;
        record.sanitize();
        let json = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<ImageRecord>(&json).unwrap(), record);
        assert!(serde_json::from_str::<ImageRecord>(r#"{"marks":"1,2"}"#).is_err());
    }

    #[test]
    fn cfu_and_colours() {
        let cfu = cfu_per_ml(150, 0.1, 1e-6).unwrap();
        assert!((cfu / 1.5e9 - 1.0).abs() < 1e-12);
        assert_eq!(cfu_per_ml(150, 0.0, 1e-6), None);
        assert_eq!(guess_colour("well1_DAPI.tif", &[]), [0, 0, 255]);
        assert_eq!(guess_colour("a-Alexa594.png", &[]), [255, 0, 0]);
        assert_eq!(guess_colour("x.png", &[[0, 0, 255]]), [0, 255, 0]);
    }
}
