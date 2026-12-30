// SPDX-License-Identifier: GPL-3.0-or-later
//! What kind of problem a chart error is, so the app can say what to do
//! without reading the words of the message.

use crate::engine::{MISSING_PREFIX, NO_ACCESS_PREFIX};

/// The kind of a message in [`crate::Engine::chart_errors`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartProblem {
    /// The chart shows, but parts can be missing.
    PartlyDamaged,
    /// Damaged, cut short or unreadable: the chart is left out.
    Unreadable,
    /// A kind of chart Dhruva cannot read.
    Unsupported,
    /// The chart's producer has cancelled it.
    Cancelled,
    /// An update file was skipped; the chart shows without it.
    UpdateIgnored,
    /// A saved Charts folder that is not there.
    Missing,
    /// A saved folder the platform does not let the app read.
    NoAccess,
    Other,
}

/// What the engine puts before a chart's error when it fails after the
/// scan.
pub(crate) const VECTOR_FAILED: &str = "vector chart could not be loaded: ";
pub(crate) const OPEN_FAILED: &str = "chart could not be opened: ";
pub(crate) const CM93_SKIPPED: &str = "CM93 cell skipped: ";
const WRAPPERS: [&str; 3] = [VECTOR_FAILED, OPEN_FAILED, CM93_SKIPPED];

/// The kind of problem `message`, an engine chart error, tells of. Only
/// the start of the message counts: the rest holds paths and file text.
pub fn chart_problem(message: &str) -> ChartProblem {
    use ChartProblem::*;
    if message.starts_with(NO_ACCESS_PREFIX) {
        return NoAccess;
    }
    if message.starts_with(MISSING_PREFIX) {
        return Missing;
    }
    // The one line for the CM93 cells past those listed.
    let more = message
        .strip_prefix("and ")
        .and_then(|m| m.strip_suffix(" more CM93 cells"));
    if more.is_some_and(|n| n.parse::<u64>().is_ok()) {
        return Unreadable;
    }
    // A chart that failed after the scan is left out, whatever the reason.
    let (message, unknown) = WRAPPERS
        .iter()
        .find_map(|w| message.strip_prefix(w))
        .map_or((message, Other), |m| (m, Unreadable));
    // The starts of `ChartError`'s texts.
    [
        ("chart partly damaged: ", PartlyDamaged),
        ("I/O error: ", Unreadable),
        ("corrupt chart: ", Unreadable),
        ("chart reader failed: ", Unreadable),
        ("unsupported projection: ", Unsupported),
        ("unsupported: ", Unsupported),
        ("update file ignored: ", UpdateIgnored),
        ("chart cancelled: ", Cancelled),
    ]
    .into_iter()
    .find(|(start, _)| message.starts_with(start))
    .map_or(unknown, |(_, kind)| kind)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dhruva_charts::ChartError;

    const BARE_AND_WRAPPED: [&str; 4] = [
        "",
        "vector chart could not be loaded: ",
        "chart could not be opened: ",
        "CM93 cell skipped: ",
    ];

    fn kind_of(e: ChartError, want: ChartProblem) {
        let text = e.to_string();
        for w in BARE_AND_WRAPPED {
            let m = format!("{w}{text}");
            assert_eq!(chart_problem(&m), want, "{m}");
        }
    }

    #[test]
    fn every_chart_error_has_its_kind() {
        use ChartProblem::*;
        let s = || "x".to_string();
        kind_of(std::io::Error::other("x").into(), Unreadable);
        kind_of(ChartError::Corrupt(s()), Unreadable);
        kind_of(ChartError::Panicked(s()), Unreadable);
        kind_of(ChartError::UnsupportedProjection(s()), Unsupported);
        kind_of(ChartError::Unsupported(s()), Unsupported);
        for inner in [
            ChartError::Corrupt(s()),
            ChartError::Unsupported(s()),
            ChartError::Cancelled(s()),
        ] {
            kind_of(ChartError::PartlyDamaged(Box::new(inner)), PartlyDamaged);
        }
        kind_of(ChartError::UpdateIgnored(s()), UpdateIgnored);
        kind_of(ChartError::Cancelled(s()), Cancelled);
        // A saved error keeps the words of the first scan.
        let saved = ChartError::Corrupt(s()).to_string();
        kind_of(ChartError::Saved(saved), Unreadable);
    }

    #[test]
    fn the_engine_texts_have_their_kind() {
        use ChartProblem::*;
        assert_eq!(chart_problem(&format!("{NO_ACCESS_PREFIX}/x")), NoAccess);
        let gone = format!("{MISSING_PREFIX}/x. If it is on a memory card, put the card back in.");
        assert_eq!(chart_problem(&gone), Missing);
        assert_eq!(chart_problem("and 3 more CM93 cells"), Unreadable);
    }

    #[test]
    fn a_chart_that_failed_later_is_unreadable_whatever_the_reason() {
        for w in &BARE_AND_WRAPPED[1..] {
            assert_eq!(chart_problem(&format!("{w}x")), ChartProblem::Unreadable);
        }
    }

    #[test]
    fn anything_else_is_other() {
        for m in [
            "could not save chart folders: x",
            "could not save chart folders: corrupt chart: x",
            "",
            "and more CM93 cells",
            "and x more CM93 cells",
        ] {
            assert_eq!(chart_problem(m), ChartProblem::Other, "{m}");
        }
    }
}
