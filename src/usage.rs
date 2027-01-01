//! Counts the questions and estimates what Claude charged for them. The numbers stay on this
//! computer.

use std::{
    collections::BTreeMap,
    ops::AddAssign,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use anyhow::{Context, Result};
use gtk::glib;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::config::data_dir;

/// Dollars per million tokens of input, of input that Claude still remembered, and of output, from
/// platform.claude.com in December 2026.
const PRICES: [(&str, f64, f64, f64); 5] = [
    ("claude-haiku-5-5", 0.10, 0.01, 0.50),
    ("claude-sonnet-5-", 2.0, 0.10, 10.0),
    ("claude-sonnet-5", 2.0, 0.20, 10.0),
    ("claude-opus-5-6", 4.0, 0.20, 20.0),
    ("claude-opus-5-5", 4.0, 0.20, 20.0),
];
/// Input that Claude is asked to remember for five minutes costs this much more.
const REMEMBER_FACTOR: f64 = 1.25;
/// The user hears about the limit once this share of it is used.
const WARNING_SHARE: f64 = 0.8;
const MILLION: f64 = 1_000_000.0;

/// What one request to Claude used.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Spent {
    pub model: String,
    pub input: u64,
    /// Input that Claude was asked to remember.
    pub stored: u64,
    /// Input that Claude still remembered.
    pub recalled: u64,
    pub output: u64,
}

impl Spent {
    /// `None` if this version does not know the price.
    pub fn dollars(&self) -> Option<f64> {
        let (_, input, recalled, output) = PRICES
            .iter()
            .find(|(name, ..)| self.model.starts_with(name))?;
        let sum = self.input as f64 * input
            + self.stored as f64 * input * REMEMBER_FACTOR
            + self.recalled as f64 * recalled
            + self.output as f64 * output;
        Some(sum / MILLION)
    }
}

/// Stops new questions once the estimated cost of a month reaches the user's limit.
#[derive(Debug, Default)]
pub struct Budget(Mutex<Funds>);

#[derive(Debug, Clone, Default)]
struct Funds {
    /// Looks like `2026-12`. A new month starts from zero.
    month: String,
    dollars: f64,
    limit: Option<f64>,
}

impl Budget {
    fn funds(&self) -> MutexGuard<'_, Funds> {
        // Every write replaces the whole value, so it is complete even after a panic elsewhere.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn update(&self, day: &str, dollars: f64, limit: Option<f64>) {
        *self.funds() = Funds {
            month: month(day).to_owned(),
            dollars,
            limit,
        };
    }

    pub fn is_used_up(&self, day: &str) -> bool {
        let funds = self.funds();
        funds.month == month(day) && funds.limit.is_some_and(|limit| funds.dollars >= limit)
    }
}

/// Whether the cost has just passed the point where the user should know about the limit.
pub fn is_getting_close(before: f64, after: f64, limit: Option<f64>) -> bool {
    limit.is_some_and(|limit| {
        let warning = limit * WARNING_SHARE;
        before < warning && after >= warning && after < limit
    })
}

fn month(day: &str) -> &str {
    day.get(..7).unwrap_or(day)
}

/// Reports what a request used as soon as it is dropped. That way an answer that the user stops
/// halfway is counted too, because Claude charges for it.
pub struct Meter {
    /// From earlier requests for the same answer.
    before: Spent,
    spent: Spent,
    reports: Option<mpsc::UnboundedSender<Spent>>,
}

impl Meter {
    pub fn new(model: &str, reports: Option<mpsc::UnboundedSender<Spent>>) -> Self {
        let spent = Spent {
            model: model.to_owned(),
            ..Spent::default()
        };
        Self {
            before: spent.clone(),
            spent,
            reports,
        }
    }

    pub fn set_input(&mut self, tokens: i64, stored: i64, recalled: i64) {
        self.spent.input = u64::try_from(tokens).unwrap_or(0);
        self.spent.stored = u64::try_from(stored).unwrap_or(0);
        self.spent.recalled = u64::try_from(recalled).unwrap_or(0);
    }

    /// The next request belongs to the same answer, so that both count as one.
    pub fn go_on(&mut self) {
        let Spent {
            input,
            stored,
            recalled,
            output,
            ..
        } = self.spent;
        self.before.input += input;
        self.before.stored += stored;
        self.before.recalled += recalled;
        self.before.output += output;
        self.spent = Spent {
            model: self.spent.model.clone(),
            ..Spent::default()
        };
    }

    pub fn set_output(&mut self, tokens: i64) {
        self.spent.output = u64::try_from(tokens).unwrap_or(0);
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.go_on();
        std::mem::swap(&mut self.spent, &mut self.before);
        // A request that Claude rejected costs nothing.
        if self.spent.input + self.spent.stored + self.spent.recalled > 0
            && let Some(reports) = &self.reports
            && reports.send(self.spent.clone()).is_err()
        {
            tracing::debug!("nobody counts the usage any more");
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Tally {
    answers: u64,
    input: u64,
    /// Versions before 0.6 did not count these two.
    #[serde(default)]
    stored: u64,
    #[serde(default)]
    recalled: u64,
    output: u64,
}

/// The sum of a day, a month or everything.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Period {
    pub answers: u64,
    pub dollars: f64,
    /// Some answers came from a model whose price this version does not know.
    pub is_incomplete: bool,
}

impl AddAssign<(&str, Tally)> for Period {
    fn add_assign(&mut self, (model, tally): (&str, Tally)) {
        self.answers += tally.answers;
        let Tally {
            input,
            stored,
            recalled,
            output,
            ..
        } = tally;
        match (Spent {
            model: model.to_owned(),
            input,
            stored,
            recalled,
            output,
        })
        .dollars()
        {
            Some(dollars) => self.dollars += dollars,
            None => self.is_incomplete = true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Summary {
    pub today: Period,
    pub month: Period,
    pub total: Period,
}

/// Every day with its models. A day looks like `2026-12-27`.
#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UsageLog(BTreeMap<String, BTreeMap<String, Tally>>);

impl UsageLog {
    /// Reads the counts. A damaged file is set aside, so that counting can go on.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&text).unwrap_or_else(|error| {
            tracing::warn!("{} is damaged: {error}", path.display());
            if let Err(error) = std::fs::rename(path, path.with_extension("damaged")) {
                tracing::warn!("could not set it aside: {error}");
            }
            Self::default()
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(path, toml::to_string(self)?).context("could not save the usage")
    }

    pub fn add(&mut self, day: &str, spent: &Spent) {
        let tally = self
            .0
            .entry(day.to_owned())
            .or_default()
            .entry(spent.model.clone())
            .or_default();
        tally.answers += 1;
        tally.input += spent.input;
        tally.stored += spent.stored;
        tally.recalled += spent.recalled;
        tally.output += spent.output;
    }

    pub fn summary(&self, today: &str) -> Summary {
        let month = month(today);
        let mut summary = Summary::default();
        for (day, models) in &self.0 {
            for (model, tally) in models {
                let entry = (model.as_str(), *tally);
                summary.total += entry;
                if day.starts_with(month) {
                    summary.month += entry;
                }
                if day == today {
                    summary.today += entry;
                }
            }
        }
        summary
    }
}

pub fn usage_file() -> PathBuf {
    data_dir().join("usage.toml")
}

/// The current day in the user's time zone.
pub fn today() -> String {
    glib::DateTime::now_local()
        .and_then(|now| now.format("%Y-%m-%d"))
        .map_or_else(|_| "unknown".to_owned(), Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn spent(model: &str) -> Spent {
        Spent {
            model: model.into(),
            input: 1_000_000,
            output: 100_000,
            ..Spent::default()
        }
    }

    #[test]
    fn adds_up_today_this_month_and_everything() {
        let mut log = UsageLog::default();
        log.add("2026-11-30", &spent("claude-sonnet-5-6"));
        log.add("2026-12-01", &spent("claude-opus-5-6"));
        log.add("2026-12-27", &spent("claude-haiku-5-5"));
        log.add("2026-12-27", &spent("claude-haiku-5-5"));
        let summary = log.summary("2026-12-27");
        assert_eq!(
            [summary.today, summary.month, summary.total].map(|p| p.answers),
            [2, 3, 4]
        );
        let cents = [summary.today, summary.month, summary.total]
            .map(|period| (period.dollars * 100.0).round());
        assert_eq!(cents, [30.0, 630.0, 930.0]);
        assert!(!summary.total.is_incomplete);
    }

    #[test]
    fn knows_that_remembered_input_is_cheaper() {
        let million = 1_000_000;
        let model = "claude-sonnet-5-6".to_owned();
        let stored = Spent {
            model: model.clone(),
            stored: million,
            ..Spent::default()
        };
        let recalled = Spent {
            model,
            recalled: million,
            ..Spent::default()
        };
        assert_eq!(
            [stored, recalled].map(|spent| spent.dollars()),
            [Some(2.5), Some(0.1)]
        );
    }

    #[test]
    fn reads_the_counts_of_earlier_versions() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("usage.toml");
        let text = "[2026-12-27.claude-sonnet-5-6]\nanswers = 1\ninput = 1000000\noutput = 0\n";
        std::fs::write(&path, text).unwrap();
        assert_eq!(
            UsageLog::load(&path).summary("2026-12-27").today.dollars,
            2.0
        );
    }

    #[test]
    fn admits_that_it_does_not_know_a_price() {
        let mut log = UsageLog::default();
        log.add("2026-12-27", &spent("claude-future-9"));
        let today = log.summary("2026-12-27").today;
        assert_eq!((today.answers, today.is_incomplete), (1, true));
    }

    #[test]
    fn stops_at_the_limit_until_the_next_month() {
        let budget = Budget::default();
        assert!(!budget.is_used_up("2026-12-27"));
        budget.update("2026-12-27", 5.0, Some(5.0));
        assert!(budget.is_used_up("2026-12-31"));
        assert!(!budget.is_used_up("2027-01-01"));
        budget.update("2026-12-27", 5.0, None);
        assert!(!budget.is_used_up("2026-12-27"));
    }

    #[rstest]
    #[case(3.9, 4.1, Some(5.0), true)]
    #[case(4.1, 4.2, Some(5.0), false)]
    #[case(3.9, 5.1, Some(5.0), false)]
    #[case(3.9, 4.1, None, false)]
    fn warns_once(
        #[case] before: f64,
        #[case] after: f64,
        #[case] limit: Option<f64>,
        #[case] warns: bool,
    ) {
        assert_eq!(is_getting_close(before, after, limit), warns);
    }

    #[test]
    fn survives_saving_and_a_damaged_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new/usage.toml");
        let mut log = UsageLog::default();
        log.add("2026-12-27", &spent("claude-sonnet-5-6"));
        log.save(&path).unwrap();
        assert_eq!(UsageLog::load(&path), log);

        std::fs::write(&path, "nonsense").unwrap();
        assert_eq!(UsageLog::load(&path), UsageLog::default());
        assert!(path.with_extension("damaged").exists());
    }

    #[rstest]
    #[case(500, true)]
    #[case(0, false)]
    fn a_meter_reports_when_it_is_dropped(#[case] input: i64, #[case] is_reported: bool) {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let mut meter = Meter::new("claude-sonnet-5-6", Some(sender));
        meter.set_input(input, 0, 0);
        meter.set_output(7);
        drop(meter);
        assert_eq!(receiver.try_recv().is_ok(), is_reported);
    }

    #[test]
    fn a_meter_counts_two_requests_for_one_answer_once() {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let mut meter = Meter::new("claude-sonnet-5-6", Some(sender));
        for input in [500, 700] {
            meter.go_on();
            meter.set_input(input, 1, 2);
            meter.set_output(7);
        }
        drop(meter);
        let model = "claude-sonnet-5-6".to_owned();
        let sum = Spent {
            model,
            input: 1200,
            stored: 2,
            recalled: 4,
            output: 14,
        };
        assert_eq!(receiver.try_recv(), Ok(sum));
        assert!(receiver.try_recv().is_err());
    }

    #[test]
    fn names_the_day_like_a_calendar() {
        assert_eq!(today().len(), 10);
    }
}
