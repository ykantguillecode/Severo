//! Cell lines and frozen vials.

use crate::format::or_unnamed;
use chrono::{Days, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::format::today;
use crate::lab::Id;
use crate::notebook::model::Attachment;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Culture {
    pub id: Id,
    pub line: String,
    pub origin: String,
    pub medium: String,
    pub supplement: String,
    pub passage: u32,
    pub confluency: u8,
    pub vessel: String,
    pub incubator: String,
    pub last_split: NaiveDate,
    pub last_feed: NaiveDate,
    pub mycoplasma: Option<NaiveDate>,
    pub status: CultureStatus,
    pub notes: String,
    /// Passage schedule; `None` when the line has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passage_every_days: Option<u16>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}

impl Default for Culture {
    fn default() -> Self {
        Self {
            id: 0,
            line: String::new(),
            origin: String::new(),
            medium: String::new(),
            supplement: String::new(),
            passage: 0,
            confluency: 0,
            vessel: String::new(),
            incubator: String::new(),
            last_split: today(),
            last_feed: today(),
            mycoplasma: None,
            status: CultureStatus::Growing,
            notes: String::new(),
            passage_every_days: None,
            attachments: Vec::new(),
        }
    }
}

impl Culture {
    /// Confluency, in percent, from which a passage is due.
    pub const PASSAGE_FROM: u8 = 85;

    pub fn display_name(&self) -> &str {
        or_unnamed(&self.line, "New cell line")
    }

    pub fn needs_passage(&self) -> bool {
        self.passable()
            && (self.status == CultureStatus::ReadyToSplit || self.confluency >= Self::PASSAGE_FROM)
    }

    /// [`Self::needs_passage`], or the schedule says so on `on`.
    pub fn passage_due(&self, on: NaiveDate) -> bool {
        let scheduled = self.passage_every_days.is_some_and(|days| {
            self.last_split
                .checked_add_days(Days::new(days.into()))
                .is_some_and(|due| on >= due)
        });
        self.needs_passage() || (self.passable() && scheduled)
    }

    fn passable(&self) -> bool {
        !matches!(
            self.status,
            CultureStatus::Frozen | CultureStatus::Contaminated
        )
    }

    pub fn feed_age_days(&self) -> i64 {
        (today() - self.last_feed).num_days()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CultureStatus {
    #[default]
    Growing,
    ReadyToSplit,
    Starved,
    Frozen,
    Contaminated,
}

impl CultureStatus {
    pub const ALL: [Self; 5] = [
        Self::Growing,
        Self::ReadyToSplit,
        Self::Starved,
        Self::Frozen,
        Self::Contaminated,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Growing => "Growing",
            Self::ReadyToSplit => "Ready to split",
            Self::Starved => "Starved",
            Self::Frozen => "Frozen",
            Self::Contaminated => "Contaminated",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct FreezeBatch {
    pub id: Id,
    pub line: String,
    pub culture_id: Option<Id>,
    pub passage: u32,
    pub frozen: NaiveDate,
    pub vials: u32,
    pub location: String,
    /// Percent, or `None` when not measured.
    pub viability: Option<f32>,
    pub notes: String,
    pub thaws: Vec<Thaw>,
}

impl Default for FreezeBatch {
    fn default() -> Self {
        Self {
            id: 0,
            line: String::new(),
            culture_id: None,
            passage: 0,
            frozen: today(),
            vials: 0,
            location: String::new(),
            viability: None,
            notes: String::new(),
            thaws: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Thaw {
    pub date: NaiveDate,
    pub vials: u32,
    pub viability: Option<f32>,
    pub note: String,
}

impl Default for Thaw {
    fn default() -> Self {
        Self {
            date: today(),
            vials: 1,
            viability: None,
            note: String::new(),
        }
    }
}

impl FreezeBatch {
    pub fn display_name(&self) -> &str {
        or_unnamed(&self.line, "Unnamed line")
    }

    pub fn thawed(&self) -> u32 {
        self.thaws
            .iter()
            .fold(0, |sum, t| sum.saturating_add(t.vials))
    }

    pub fn remaining(&self) -> u32 {
        self.vials.saturating_sub(self.thawed())
    }

    /// Refuses a thaw of nothing or of more vials than are left.
    pub fn thaw(&mut self, thaw: Thaw) -> bool {
        let ok = thaw.vials > 0 && thaw.vials <= self.remaining();
        if ok {
            self.thaws.push(thaw);
        }
        ok
    }

    /// The total cannot drop below what has already been thawed.
    pub fn set_vials(&mut self, vials: u32) {
        self.vials = vials.max(self.thawed());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheduled_passage_falls_due_on_the_day() {
        let mut culture = Culture {
            passage_every_days: Some(3),
            ..Culture::default()
        };
        let split = culture.last_split;
        assert!(!culture.passage_due(split + Days::new(2)));
        assert!(culture.passage_due(split + Days::new(3)));
        culture.status = CultureStatus::Frozen;
        assert!(!culture.passage_due(split + Days::new(3)));
    }

    #[test]
    fn vials_cannot_be_overdrawn() {
        let mut batch = FreezeBatch {
            vials: 3,
            ..FreezeBatch::default()
        };
        let take = |vials| Thaw {
            vials,
            ..Thaw::default()
        };
        assert!(batch.thaw(take(2)));
        assert!(!batch.thaw(take(2)));
        assert!(!batch.thaw(take(0)));
        assert_eq!(batch.remaining(), 1);
        batch.set_vials(1);
        assert_eq!((batch.vials, batch.remaining()), (2, 0));
    }
}
