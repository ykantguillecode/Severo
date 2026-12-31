//! What needs doing on a day, for the daily notification.

use chrono::NaiveDate;

use crate::culture::model::CultureStatus;
use crate::lab::Lab;
use crate::notebook::model::NoteStatus;

/// Days without fresh medium before a culture is listed.
const HUNGRY_AFTER_DAYS: i64 = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DueItem {
    pub title: String,
    pub detail: &'static str,
}

/// Low stock is left out: it would repeat every day.
pub fn due(lab: &Lab, on: NaiveDate) -> Vec<DueItem> {
    let item = |title: &str, detail| DueItem {
        title: title.to_owned(),
        detail,
    };
    let mut items = Vec::new();
    for culture in &lab.cultures {
        if culture.passage_due(on) {
            items.push(item(culture.display_name(), "passage due"));
        }
        let alive = !matches!(
            culture.status,
            CultureStatus::Frozen | CultureStatus::Contaminated
        );
        if alive && (on - culture.last_feed).num_days() >= HUNGRY_AFTER_DAYS {
            items.push(item(culture.display_name(), "feed"));
        }
    }
    for note in &lab.notebook {
        if note.status == NoteStatus::Planned && note.date <= on {
            items.push(item(note.display_title(), "planned"));
        }
    }
    for reagent in &lab.reagents {
        if reagent.expiry == Some(on) {
            items.push(item(reagent.display_name(), "expires today"));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use chrono::Days;

    use super::*;
    use crate::culture::model::Culture;

    #[test]
    fn a_scheduled_passage_is_due_on_its_day_and_stays_due() {
        let culture = Culture {
            line: "HeLa".to_owned(),
            passage_every_days: Some(3),
            ..Culture::default()
        };
        let split = culture.last_split;
        let lab = Lab {
            cultures: vec![culture],
            ..Lab::default()
        };
        let passage = |days| {
            due(&lab, split + Days::new(days))
                .iter()
                .any(|d| d.detail == "passage due")
        };
        assert!(!passage(2), "tomorrow");
        assert!(passage(3), "today");
        assert!(passage(9), "overdue");
    }
}
