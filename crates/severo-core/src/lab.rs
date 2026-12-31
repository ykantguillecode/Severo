//! The lab: everything that is persisted as JSON in one file.

use crate::format::{or_unnamed, today};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::blots::model::Blot;
use crate::counts::CellCount;
use crate::culture::model::{Culture, FreezeBatch};
use crate::growth::model::GrowthCurve;
use crate::images::ImageRecord;
use crate::inventory::model::Reagent;
use crate::notebook::model::{Attachment, Note};
use crate::plates::model::Plate;
use crate::protocols::model::Protocol;
use crate::stocks::model::Stock;
use crate::timers::model::BenchTimer;

pub type Id = u64;

/// Highest lab file schema this build can read and write.
/// 2 added plates and freeze batches. 3 added blots, antibodies, qPCR plates and
/// note attachments. 4 added attachments on plates, blots, cultures and stocks,
/// cell counts, passage schedules, growth curves, images and notifications. Newer files are refused; the released 0.1.0-alpha has no
/// such check and drops both on its next save.
pub const SCHEMA: u32 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Follow system",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }
}

/// The interface accent. The colours live in the UI crate, which checks that
/// each one reads well on both themes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accent {
    #[default]
    Teal,
    Blue,
    Violet,
    Rose,
    Amber,
    Graphite,
}

impl Accent {
    pub const ALL: [Self; 6] = [
        Self::Teal,
        Self::Blue,
        Self::Violet,
        Self::Rose,
        Self::Amber,
        Self::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Teal => "Teal",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Rose => "Rose",
            Self::Amber => "Amber",
            Self::Graphite => "Graphite",
        }
    }
}

/// A line of work. Turning one off only hides its sidebar entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    Cells,
    Molecular,
    Proteins,
}

impl Area {
    pub const ALL: [Self; 3] = [Self::Cells, Self::Molecular, Self::Proteins];

    pub fn label(self) -> &'static str {
        match self {
            Self::Cells => "Cells",
            Self::Molecular => "Molecular",
            Self::Proteins => "Proteins",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Areas {
    pub cells: bool,
    pub molecular: bool,
    pub proteins: bool,
}

impl Default for Areas {
    fn default() -> Self {
        Self {
            cells: true,
            molecular: true,
            proteins: true,
        }
    }
}

impl Areas {
    pub fn get(&self, area: Area) -> bool {
        match area {
            Area::Cells => self.cells,
            Area::Molecular => self.molecular,
            Area::Proteins => self.proteins,
        }
    }

    pub fn get_mut(&mut self, area: Area) -> &mut bool {
        match area {
            Area::Cells => &mut self.cells,
            Area::Molecular => &mut self.molecular,
            Area::Proteins => &mut self.proteins,
        }
    }
}

/// Interface scale limits; a hand-edited file cannot leave them.
pub const SCALE_RANGE: (f32, f32) = (0.8, 1.5);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: ThemeChoice,
    // Defaults are not written, so a file nobody customized stays as it was.
    #[serde(skip_serializing_if = "is_default")]
    pub accent: Accent,
    /// Interface scale; read it through [`Settings::scale`].
    #[serde(skip_serializing_if = "is_one")]
    pub scale: f32,
    #[serde(skip_serializing_if = "is_default")]
    pub areas: Areas,
    /// No transitions at all.
    #[serde(skip_serializing_if = "is_default")]
    pub reduce_motion: bool,
    /// System notifications for timers and what is due.
    #[serde(skip_serializing_if = "is_true")]
    pub notifications: bool,
    /// The last day whose daily summary was sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_digest: Option<NaiveDate>,
    /// The Salas program; blank finds it where it is usually installed.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub salas_path: String,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_one(scale: &f32) -> bool {
    *scale == 1.0
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeChoice::default(),
            accent: Accent::default(),
            scale: 1.0,
            areas: Areas::default(),
            reduce_motion: false,
            notifications: true,
            last_digest: None,
            salas_path: String::new(),
        }
    }
}

impl Settings {
    pub fn scale(&self) -> f32 {
        if self.scale.is_finite() {
            self.scale.clamp(SCALE_RANGE.0, SCALE_RANGE.1)
        } else {
            1.0
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Lab {
    pub schema: u32,
    pub name: String,
    pub notebook: Vec<Note>,
    pub protocols: Vec<Protocol>,
    pub cultures: Vec<Culture>,
    pub reagents: Vec<Reagent>,
    pub stocks: Vec<Stock>,
    pub timers: Vec<BenchTimer>,
    pub plates: Vec<Plate>,
    pub freezes: Vec<FreezeBatch>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blots: Vec<Blot>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub counts: Vec<CellCount>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub growth: Vec<GrowthCurve>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageRecord>,
    pub next_id: Id,
    pub settings: Settings,
}

impl Default for Lab {
    fn default() -> Self {
        Self {
            schema: SCHEMA,
            name: "My lab".to_owned(),
            notebook: Vec::new(),
            protocols: Vec::new(),
            cultures: Vec::new(),
            reagents: Vec::new(),
            stocks: Vec::new(),
            timers: Vec::new(),
            plates: Vec::new(),
            freezes: Vec::new(),
            blots: Vec::new(),
            counts: Vec::new(),
            growth: Vec::new(),
            images: Vec::new(),
            next_id: 1,
            settings: Settings::default(),
        }
    }
}

impl Lab {
    pub fn new_id(&mut self) -> Id {
        let id = self.next_id;
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub fn display_name(&self) -> &str {
        or_unnamed(&self.name, "My lab")
    }

    pub fn is_empty(&self) -> bool {
        self.notebook.is_empty()
            && self.protocols.is_empty()
            && self.cultures.is_empty()
            && self.reagents.is_empty()
            && self.stocks.is_empty()
            && self.plates.is_empty()
            && self.freezes.is_empty()
            && self.blots.is_empty()
            && self.counts.is_empty()
            && self.growth.is_empty()
            && self.images.is_empty()
    }

    pub fn count(&self, id: Id) -> Option<&CellCount> {
        self.counts.iter().find(|c| c.id == id)
    }

    /// Removes a cell count. Growth points that read it keep its hours and value.
    pub fn delete_count(&mut self, id: Id) {
        let mut growth = std::mem::take(&mut self.growth);
        for curve in &mut growth {
            let zero = curve.time_zero(self);
            let linked = |p: &crate::growth::model::GrowthPoint| p.count_id == Some(id);
            if !curve.series.iter().any(|s| s.points.iter().any(linked)) {
                continue;
            }
            let resolved: Vec<Vec<(f64, f64)>> = curve
                .series
                .iter()
                .map(|s| {
                    s.points
                        .iter()
                        .map(|p| curve.resolve(p, self, zero))
                        .collect()
                })
                .collect();
            // Kept, or the other linked points would move if this count set it.
            curve.start = zero;
            for (series, values) in curve.series.iter_mut().zip(resolved) {
                for (point, (hours, value)) in series.points.iter_mut().zip(values) {
                    if point.count_id == Some(id) {
                        (point.hours, point.value, point.count_id) = (hours, value, None);
                    }
                }
            }
        }
        self.growth = growth;
        self.counts.retain(|c| c.id != id);
    }

    /// Removes an image record; its files stay, and counts made from it too.
    pub fn delete_image(&mut self, id: Id) {
        self.images.retain(|i| i.id != id);
        for count in &mut self.counts {
            if count.image_id == Some(id) {
                count.image_id = None;
            }
        }
    }

    pub fn notes_newest_first(&self) -> Vec<&Note> {
        let mut notes: Vec<&Note> = self.notebook.iter().collect();
        notes.sort_by_key(|n| std::cmp::Reverse((n.date, n.created)));
        notes
    }

    /// The attachments of whichever record has `id`; ids are unique across the lab.
    pub fn attachments_mut(&mut self, id: Id) -> Option<&mut Vec<Attachment>> {
        let notes = self.notebook.iter_mut().map(|r| (r.id, &mut r.attachments));
        let plates = self.plates.iter_mut().map(|r| (r.id, &mut r.attachments));
        let blots = self.blots.iter_mut().map(|r| (r.id, &mut r.attachments));
        let cultures = self.cultures.iter_mut().map(|r| (r.id, &mut r.attachments));
        let stocks = self.stocks.iter_mut().map(|r| (r.id, &mut r.attachments));
        notes
            .chain(plates)
            .chain(blots)
            .chain(cultures)
            .chain(stocks)
            .find_map(|(owner, list)| (owner == id).then_some(list))
    }

    /// Removes a notebook entry and the links that pointed at it.
    pub fn delete_note(&mut self, id: Id) {
        self.notebook.retain(|n| n.id != id);
        for plate in &mut self.plates {
            if plate.note_id == Some(id) {
                plate.note_id = None;
            }
        }
        for blot in &mut self.blots {
            if blot.note_id == Some(id) {
                blot.note_id = None;
            }
        }
        for curve in &mut self.growth {
            if curve.note_id == Some(id) {
                curve.note_id = None;
            }
        }
        for image in &mut self.images {
            if image.note_id == Some(id) {
                image.note_id = None;
            }
        }
    }

    /// Removes a protocol and unlinks the notebook entries that used it.
    pub fn delete_protocol(&mut self, id: Id) {
        self.protocols.retain(|p| p.id != id);
        for note in &mut self.notebook {
            if note.protocol_id == Some(id) {
                note.protocol_id = None;
            }
        }
    }

    /// Removes a reagent and the blot probes' antibody links to it.
    pub fn delete_reagent(&mut self, id: Id) {
        self.reagents.retain(|r| r.id != id);
        for probe in self.blots.iter_mut().flat_map(|b| &mut b.probes) {
            if probe.primary == Some(id) {
                probe.primary = None;
            }
            if probe.secondary == Some(id) {
                probe.secondary = None;
            }
        }
    }

    /// Removes a culture. Its frozen vials are physical, so the batches stay, as do its counts.
    pub fn delete_culture(&mut self, id: Id) {
        self.cultures.retain(|c| c.id != id);
        for batch in &mut self.freezes {
            if batch.culture_id == Some(id) {
                batch.culture_id = None;
            }
        }
        for count in &mut self.counts {
            if count.culture_id == Some(id) {
                count.culture_id = None;
            }
        }
        for curve in &mut self.growth {
            if curve.culture_id == Some(id) {
                curve.culture_id = None;
            }
        }
    }

    pub fn needs_passage(&self) -> usize {
        let today = today();
        self.cultures
            .iter()
            .filter(|c| c.passage_due(today))
            .count()
    }

    pub fn low_stock(&self) -> usize {
        self.reagents.iter().filter(|r| r.is_low()).count()
    }
}

#[cfg(test)]
mod tests {
    use crate::lab::{Lab, Settings};

    #[test]
    fn old_settings_load_with_defaults_and_scale_stays_in_range() {
        let s: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert_eq!(
            (s.scale(), s.areas.proteins, s.reduce_motion),
            (1.0, true, false)
        );
        let wild = Settings {
            scale: 40.0,
            ..Settings::default()
        };
        assert_eq!(wild.scale(), 1.5);
    }

    #[test]
    fn deleting_records_unlinks_but_keeps_plates_and_batches() {
        let mut lab = crate::demo::lab();
        let note = lab.plates[0].note_id.unwrap();
        let culture = lab.freezes[0].culture_id.unwrap();
        lab.counts.push(crate::counts::CellCount {
            culture_id: Some(culture),
            ..Default::default()
        });
        lab.delete_note(note);
        lab.delete_culture(culture);
        assert_eq!(lab.counts.last().unwrap().culture_id, None);
        assert_eq!(
            (lab.plates[0].note_id, lab.freezes[0].culture_id),
            (None, None)
        );
        assert_eq!(lab.freezes.len(), 2);
    }

    #[test]
    fn a_linked_point_follows_its_count_and_survives_its_deletion() {
        use crate::counts::{CellCount, SquareCount};
        use crate::growth::model::{GrowthCurve, GrowthPoint, GrowthSeries};

        let now = chrono::Local::now();
        let count = |id, hours, live| CellCount {
            id,
            at: now + chrono::Duration::hours(hours),
            squares: vec![SquareCount { live, dead: 0 }],
            ..CellCount::default()
        };
        let linked = |id| GrowthPoint {
            count_id: Some(id),
            ..GrowthPoint::default()
        };
        let mut lab = Lab {
            counts: vec![count(1, 0, 10), count(2, 24, 20)],
            growth: vec![GrowthCurve {
                series: vec![GrowthSeries {
                    points: vec![linked(1), linked(2)],
                    ..GrowthSeries::default()
                }],
                ..GrowthCurve::default()
            }],
            ..Lab::default()
        };
        let data = |lab: &Lab| lab.growth[0].data(&lab.growth[0].series[0], lab);
        assert_eq!(data(&lab), [(0.0, 2e5), (24.0, 4e5)]);
        lab.counts[1].squares[0].live = 30;
        assert_eq!(data(&lab), [(0.0, 2e5), (24.0, 6e5)]);
        lab.delete_count(1);
        lab.delete_count(2);
        assert_eq!(data(&lab), [(0.0, 2e5), (24.0, 6e5)]);
        assert!(lab.counts.is_empty());
    }

    #[test]
    fn deleting_a_note_unlinks_blots_too() {
        let mut lab = crate::demo::lab();
        let note = lab.blots[0].note_id.unwrap();
        lab.delete_note(note);
        assert_eq!(lab.blots[0].note_id, None);
    }

    #[test]
    fn deleting_a_protocol_unlinks_notes() {
        let mut lab = crate::demo::lab();
        let protocol = lab.notebook.iter().find_map(|n| n.protocol_id).unwrap();
        lab.delete_protocol(protocol);
        assert!(lab.notebook.iter().all(|n| n.protocol_id != Some(protocol)));
        assert!(lab.protocols.iter().all(|p| p.id != protocol));
    }

    #[test]
    fn deleting_a_reagent_unlinks_probes() {
        let mut lab = crate::demo::lab();
        let probe = &lab.blots[0].probes[0];
        let (primary, secondary) = (probe.primary.unwrap(), probe.secondary.unwrap());
        lab.delete_reagent(primary);
        let probe = &lab.blots[0].probes[0];
        assert_eq!((probe.primary, probe.secondary), (None, Some(secondary)));
        lab.delete_reagent(secondary);
        assert_eq!(lab.blots[0].probes[0].secondary, None);
        assert!(
            lab.reagents
                .iter()
                .all(|r| r.id != primary && r.id != secondary)
        );
    }

    #[test]
    fn deleting_a_probe_purges_its_signals() {
        let mut lab: Lab = crate::demo::lab();
        let blot = &mut lab.blots[0];
        let gone = blot.probes[0].id;
        let kept = blot.probes[1].id;
        blot.delete_probe(gone);
        assert_eq!(blot.probes.len(), 1);
        assert!(blot.lanes.iter().all(|l| !l.signals.contains_key(&gone)));
        assert!(blot.lanes.iter().all(|l| l.signals.contains_key(&kept)));
    }
}
