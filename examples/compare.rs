//! Asks Claude the same questions with different models and picture sizes, and prints how long the
//! answers took, whether they were right, and what they cost. Part of the automatic test.

use std::{io::Write as _, sync::Arc};

use anyhow::{Context, Result};
use linux_buddy::{
    answer::Claude,
    secrets::{self, Service},
    selftest::ask_about_test_screen,
    usage::{Budget, today},
};
use tokio::sync::mpsc;

/// Dollars. The comparison stops here, whatever happens.
const LIMIT: f64 = 0.40;
const ROUNDS: usize = 2;
const VARIANTS: [(&str, bool, u32); 6] = [
    ("claude-sonnet-5-6", true, 1920),
    ("claude-sonnet-5-6", true, 1440),
    ("claude-sonnet-5-6", true, 1200),
    ("claude-haiku-5-5", true, 1920),
    ("claude-haiku-5-5", false, 1920),
    ("claude-haiku-5-5", true, 1440),
];

#[tokio::main]
async fn main() -> Result<()> {
    let key = secrets::load(Service::Claude)
        .await?
        .context("there is no Claude key")?;
    let budget = Arc::new(Budget::default());
    let mut output = std::io::stdout();
    let mut total = 0.0;
    for (model, can_think, width) in VARIANTS {
        let (reports, mut spent) = mpsc::unbounded_channel();
        let engine = Claude::with_key(&key, model)?
            .reporting_to(reports)
            .within(Arc::clone(&budget));
        let engine = if can_think {
            engine
        } else {
            engine.without_thinking()
        };
        let thinking = if can_think { "" } else { ", no thinking" };
        writeln!(output, "{model}{thinking}, picture {width} wide")?;
        let mut cost = 0.0;
        for _ in 0..ROUNDS {
            for line in ask_about_test_screen(&engine, width).await? {
                writeln!(output, "  {line}")?;
            }
            while let Ok(report) = spent.try_recv() {
                cost += report.dollars().unwrap_or(0.0);
            }
            budget.update(&today(), total + cost, Some(LIMIT));
        }
        total += cost;
        writeln!(output, "  cost ${cost:.4}")?;
        output.flush()?;
    }
    writeln!(output, "total ${total:.4}")?;
    Ok(())
}
