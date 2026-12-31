//! System notifications. The UI does not run while the window is hidden, so a
//! thread owns the clock; after the window closes, `--wait-timers` rings.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use chrono::{DateTime, Days, Local, NaiveDate};
use severo_core::due::due;

use crate::lab::Lab;
use crate::storage;

/// Longest sleep: covers a suspended computer and a changed clock.
const NAP: Duration = Duration::from_secs(30);
const DIGEST_HOUR: u32 = 8;
const DIGEST_LINES: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Due {
    key: String,
    at: DateTime<Local>,
    title: String,
    body: String,
}

/// Removes and returns what is due at `now` and was not fired before.
fn take_due(list: &mut Vec<Due>, fired: &mut HashSet<String>, now: DateTime<Local>) -> Vec<Due> {
    let (ready, later): (Vec<Due>, Vec<Due>) = list.drain(..).partition(|d| d.at <= now);
    *list = later;
    ready
        .into_iter()
        .filter(|d| fired.insert(d.key.clone()))
        .collect()
}

/// One item per running timer.
fn timers(lab: &Lab) -> impl Iterator<Item = Due> {
    lab.timers.iter().filter_map(|t| {
        let at = t.ends_at?;
        Some(Due {
            key: format!("timer-{}-{}", t.id, at.timestamp_millis()),
            at,
            title: format!("{} finished", t.display_label()),
            body: "Severo timer".to_owned(),
        })
    })
}

fn digest_time(date: NaiveDate) -> Option<DateTime<Local>> {
    date.and_hms_opt(DIGEST_HOUR, 0, 0)?
        .and_local_timezone(Local)
        .earliest()
}

fn digest_key(date: NaiveDate) -> String {
    format!("digest-{date}")
}

/// The summary of what is due on `date`; none when nothing is.
fn digest(lab: &Lab, date: NaiveDate) -> Option<Due> {
    let items = due(lab, date);
    if items.is_empty() {
        return None;
    }
    let mut lines: Vec<String> = items
        .iter()
        .take(DIGEST_LINES)
        .map(|i| format!("{}: {}", i.title, i.detail))
        .collect();
    if items.len() > DIGEST_LINES {
        lines.push(format!("and {} more", items.len() - DIGEST_LINES));
    }
    Some(Due {
        key: digest_key(date),
        at: digest_time(date)?,
        title: "Due today".to_owned(),
        body: lines.join("\n"),
    })
}

/// Everything to ring for: running timers, today's summary unless it had gone
/// out when the app started, and the next morning's.
pub fn items(lab: &Lab, now: DateTime<Local>, digest_at_start: Option<NaiveDate>) -> Vec<Due> {
    let today = now.date_naive();
    let mut list: Vec<Due> = timers(lab).collect();
    if digest_at_start != Some(today) {
        list.extend(digest(lab, today));
    }
    if digest_time(today).is_some_and(|at| now >= at)
        && let Some(tomorrow) = today.checked_add_days(Days::new(1))
    {
        list.extend(digest(lab, tomorrow));
    }
    list
}

pub fn show(title: &str, body: &str) -> Result<(), String> {
    let mut n = notify_rust::Notification::new();
    n.appname("Severo").summary(title);
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        // The body is markup there.
        let body = body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        n.body(&body)
            .icon("severo")
            .hint(notify_rust::Hint::DesktopEntry("severo".to_owned()))
            .sound_name("alarm-clock-elapsed");
    }
    #[cfg(windows)]
    n.body(body)
        .app_id("ykantguillecode.Severo")
        .sound_name("Reminder");
    #[cfg(target_os = "macos")]
    {
        static APP: std::sync::Once = std::sync::Once::new();
        APP.call_once(|| {
            let _ = notify_rust::set_application("io.github.ykantguillecode.severo");
        });
        n.body(body).sound_name("Ping");
    }
    n.show()
        .map(|_| ())
        .map_err(|e| format!("Could not send the notification: {e}"))
}

pub struct Notifier {
    tx: Sender<Vec<Due>>,
    errors: Receiver<String>,
    sent: Vec<Due>,
    digest_at_start: Option<NaiveDate>,
}

impl Notifier {
    pub fn start(ctx: egui::Context, digest_at_start: Option<NaiveDate>) -> Self {
        let (tx, rx) = mpsc::channel::<Vec<Due>>();
        let (error_tx, errors) = mpsc::channel();
        thread::spawn(move || {
            let mut list: Vec<Due> = Vec::new();
            let mut fired = HashSet::new();
            let mut ring = |list: &mut Vec<Due>| {
                for due in take_due(list, &mut fired, Local::now()) {
                    if let Err(err) = show(&due.title, &due.body) {
                        let _ = error_tx.send(err);
                    }
                    // So the window catches up with a finished timer.
                    ctx.request_repaint();
                }
            };
            loop {
                ring(&mut list);
                let now = Local::now();
                let wait = list
                    .iter()
                    .map(|d| (d.at - now).to_std().unwrap_or_default())
                    .min()
                    .map_or(NAP, |next| next.min(NAP));
                match rx.recv_timeout(wait) {
                    Ok(new) => {
                        // Or a timer the UI has just ticked would be lost.
                        ring(&mut list);
                        list = new;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });
        Self {
            tx,
            errors,
            sent: Vec::new(),
            digest_at_start,
        }
    }

    /// Sends the lab's list to the thread when it changed. Returns the day
    /// whose summary has just become due.
    pub fn update(&mut self, lab: &Lab) -> Option<NaiveDate> {
        let now = Local::now();
        let list = if lab.settings.notifications {
            items(lab, now, self.digest_at_start)
        } else {
            Vec::new()
        };
        let today = now.date_naive();
        let key = digest_key(today);
        let digest_due = list.iter().any(|d| d.key == key && d.at <= now);
        if list != self.sent {
            let _ = self.tx.send(list.clone());
            self.sent = list;
        }
        digest_due.then_some(today)
    }

    pub fn error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
}

/// Names the one process allowed to ring for a closed lab.
pub fn waiter_file(lab: &Path) -> PathBuf {
    lab.with_extension("waiter")
}

/// Starts a copy of the app that outlives this one and rings the timers.
pub fn spawn_waiter(lab: &Path) -> std::io::Result<()> {
    // Inside an AppImage the running binary is gone once the app exits.
    let exe = match std::env::var_os("APPIMAGE") {
        Some(path) => PathBuf::from(path),
        None => std::env::current_exe()?,
    };
    Command::new(exe)
        .arg("--wait-timers")
        .arg(lab)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
}

/// The `--wait-timers` mode: no window and no lock, since a held lock would
/// make a reopened app read-only.
pub fn wait_timers(path: &Path) {
    let Ok(Some(lab)) = storage::load(path) else {
        return;
    };
    if !lab.settings.notifications {
        return;
    }
    let marker = waiter_file(path);
    let pid = std::process::id().to_string();
    if std::fs::write(&marker, &pid).is_err() {
        return;
    }
    wait(timers(&lab).collect(), &marker, &pid, |due| {
        let _ = show(&due.title, &due.body);
    });
}

/// Rings each item at its time while `marker` still holds `pid`.
fn wait(mut list: Vec<Due>, marker: &Path, pid: &str, mut ring: impl FnMut(&Due)) {
    let mine = || std::fs::read_to_string(marker).is_ok_and(|text| text == pid);
    list.sort_by_key(|d| d.at);
    for due in list {
        while let Ok(left) = (due.at - Local::now()).to_std()
            && !left.is_zero()
        {
            thread::sleep(left.min(NAP));
        }
        if !mine() {
            return;
        }
        ring(&due);
    }
    if mine() {
        let _ = std::fs::remove_file(marker);
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::notebook::model::{Note, NoteStatus};
    use crate::timers::model::BenchTimer;

    fn item(key: &str, at: DateTime<Local>) -> Due {
        Due {
            key: key.to_owned(),
            at,
            title: key.to_owned(),
            body: String::new(),
        }
    }

    #[test]
    fn a_due_item_fires_once_and_later_ones_stay() {
        let now = Local::now();
        let mut fired = HashSet::new();
        let old = vec![
            item("on time", now),
            item("later", now + TimeDelta::hours(1)),
        ];
        let mut list = old.clone();
        // What the thread does with the old list just before replacing it.
        let ready = take_due(&mut list, &mut fired, now);
        assert_eq!(ready, [old[0].clone()]);
        assert_eq!(list, [old[1].clone()]);
        let mut again = old.clone();
        assert!(take_due(&mut again, &mut fired, now).is_empty());
        assert_eq!(again.len(), 1);
    }

    #[test]
    fn the_list_holds_running_timers_and_the_summaries() {
        let now = digest_time(crate::format::today()).unwrap() + TimeDelta::hours(1);
        let today = now.date_naive();
        let timer = |id, ends_at, done| BenchTimer {
            id,
            ends_at,
            done,
            ..BenchTimer::default()
        };
        let mut lab = Lab {
            timers: vec![
                timer(1, Some(now + TimeDelta::minutes(5)), false),
                timer(2, None, false),
                timer(3, None, true),
            ],
            ..Lab::default()
        };
        assert_eq!(items(&lab, now, None).len(), 1, "nothing due, no summary");

        lab.notebook = (0..7)
            .map(|i| Note {
                id: 10 + i,
                date: today,
                title: format!("Plan {i}"),
                status: NoteStatus::Planned,
                ..Note::default()
            })
            .collect();
        let list = items(&lab, now, None);
        assert_eq!(list.len(), 3, "timer, today and tomorrow");
        assert!(list[1].at < now && list[2].at > now);
        assert!(list[1].body.ends_with("and 2 more"), "{}", list[1].body);
        assert_eq!(list[1].body.lines().count(), 6);
        // Already sent when the app started: only tomorrow's.
        let list = items(&lab, now, Some(today));
        assert_eq!(list.len(), 2);
        assert!(list[1].at > now);
    }

    #[test]
    fn a_waiter_stops_when_the_marker_is_no_longer_its_own() {
        let marker = crate::test_window::scratch("waiter").with_extension("waiter");
        let past = Local::now() - TimeDelta::seconds(1);
        let list = vec![item("a", past), item("b", past)];
        let rung = |pid: &str, take_over: bool| {
            std::fs::write(&marker, "1").unwrap();
            let mut names = Vec::new();
            wait(list.clone(), &marker, pid, |d| {
                names.push(d.title.clone());
                if take_over {
                    std::fs::write(&marker, "2").unwrap();
                }
            });
            (names.len(), marker.exists())
        };
        assert_eq!(rung("1", false), (2, false), "rings both and cleans up");
        assert_eq!(rung("1", true), (1, true));
        assert_eq!(rung("3", false), (0, true));
    }
}
