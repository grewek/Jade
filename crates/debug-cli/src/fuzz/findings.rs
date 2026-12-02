//! What the fuzzer found. The same fault shows up in many steps and runs with
//! other numbers in its text, so findings are grouped by their text without
//! the numbers and reported once, with where each was first seen.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use jade_debug_protocol::SinceMark;

use super::waits::Between;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// The app panicked or ended by itself.
    Crash,
    /// The app lives but stopped answering.
    Hang,
    /// What the invariants query reported.
    Invariant,
    /// A frame over its budget.
    SlowFrame,
    /// A step that did not do what its kind has to do.
    Effect,
    /// The editor lost the focus with nothing to take it.
    Focus,
    /// A step that is not an edit changed the text.
    Write,
    /// Typed text did not arrive whole.
    Typed,
    /// Undo or redo did not give back the text it had to.
    Undo,
    /// The saved file is not the editor's text.
    Disk,
}

impl Kind {
    /// Whether a run cannot go on, and a CI run has to fail.
    pub(super) fn ends_the_app(self) -> bool {
        matches!(self, Kind::Crash | Kind::Hang)
    }

    fn label(self) -> &'static str {
        match self {
            Kind::Crash => "crash",
            Kind::Hang => "hang",
            Kind::Invariant => "invariant",
            Kind::SlowFrame => "slow frame",
            Kind::Effect => "no effect",
            Kind::Focus => "focus",
            Kind::Write => "wrote without an edit",
            Kind::Typed => "typed text",
            Kind::Undo => "undo round trip",
            Kind::Disk => "disk",
        }
    }
}

/// Where a finding was first seen.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub seed: u64,
    /// The step after which it showed; 0 is opening the note.
    pub step: u32,
    /// The last steps up to that one, oldest first.
    pub trail: Vec<String>,
}

#[derive(Debug)]
pub(super) struct Finding {
    pub kind: Kind,
    pub text: String,
    pub first: Seen,
    pub times: u32,
}

/// A finding to look for again: its kind, and its text without the numbers.
#[derive(Debug, Clone)]
pub(super) struct Target {
    kind: Kind,
    signature: String,
}

impl Target {
    /// Whether the catalog has an expectation for the finding.
    pub(super) fn can_be_expected(&self) -> bool {
        super::scenario::can_expect(self.kind, &self.signature).is_ok()
    }
}

impl Finding {
    pub(super) fn target(&self) -> Target {
        Target {
            kind: self.kind,
            signature: signature(&self.text),
        }
    }
}

/// Most different findings kept; further ones are only counted.
const MAX_FINDINGS: usize = 100;

#[derive(Debug, Default)]
pub(super) struct Findings {
    pub list: Vec<Finding>,
    pub dropped: u32,
    /// The app is a debug build, whose frame times say nothing (`CLAUDE.md`).
    pub debug_build: bool,
    /// How often each reason excused a step. Shown, so that a reason given
    /// too freely stands out.
    pub excuses: BTreeMap<String, u32>,
    /// How often each exception let a step that is no edit write.
    pub writes: BTreeMap<String, u32>,
    /// `type` steps checked for arriving whole, and left out by reason.
    /// The reasons are shown, so that one given too freely stands out.
    pub typed_checked: u32,
    pub typed_skipped: BTreeMap<String, u32>,
    /// Undo checks back to the checkpoint, and the weaker ones where steps
    /// were dropped or undone past it.
    pub undo_full: u32,
    pub undo_dropped: u32,
    pub undo_rewound: u32,
    /// Times the saved file was compared.
    pub disk_checks: u32,
    /// Clock steps with an edit before and after them, and how often they let
    /// the autosave become due there.
    pub waits_between: u32,
    pub saves_between: u32,
}

fn count(counts: &mut BTreeMap<String, u32>, key: &str) {
    match counts.get_mut(key) {
        Some(times) => *times += 1,
        None => {
            counts.insert(key.to_owned(), 1);
        }
    }
}

/// `counts` as a section of the report; nothing when there are none.
fn section(out: &mut String, title: &str, counts: &BTreeMap<String, u32>) {
    if counts.is_empty() {
        return;
    }
    let _ = write!(out, "\n\n{title}:");
    for (key, times) in counts {
        let _ = write!(out, "\n  {times:>6}  {key}");
    }
}

/// `text` with every run of digits replaced by `#`.
fn signature(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('#') {
            out.push('#');
        }
    }
    out
}

impl Findings {
    /// Adds a finding; `true` if it is a new one.
    pub(super) fn add(&mut self, kind: Kind, text: &str, seen: impl FnOnce() -> Seen) -> bool {
        let same = signature(text);
        let known = self
            .list
            .iter_mut()
            .find(|f| f.kind == kind && signature(&f.text) == same);
        if let Some(finding) = known {
            finding.times += 1;
            return false;
        }
        if self.list.len() >= MAX_FINDINGS {
            self.dropped += 1;
            return false;
        }
        self.list.push(Finding {
            kind,
            text: text.to_owned(),
            first: seen(),
            times: 1,
        });
        true
    }

    pub(super) fn get(&self, sought: &Target) -> Option<&Finding> {
        self.list
            .iter()
            .find(|f| f.kind == sought.kind && signature(&f.text) == sought.signature)
    }

    pub(super) fn has(&self, sought: &Target) -> bool {
        self.get(sought).is_some()
    }

    pub(super) fn excuse(&mut self, reason: &str) {
        count(&mut self.excuses, reason);
    }

    pub(super) fn typed_left_out(&mut self, reason: &str) {
        count(&mut self.typed_skipped, reason);
    }

    pub(super) fn allowed_write(&mut self, write: &str) {
        count(&mut self.writes, write);
    }

    pub(super) fn undo_check(&mut self, since: SinceMark) {
        match since {
            SinceMark::Steps(_) => self.undo_full += 1,
            SinceMark::Dropped => self.undo_dropped += 1,
            SinceMark::Rewound => self.undo_rewound += 1,
        }
    }

    pub(super) fn waited(&mut self, between: Between) {
        self.waits_between += between.steps;
        self.saves_between += u32::from(between.saved);
    }

    /// A frame over its budget, which is a finding in a release build only.
    pub(super) fn judges_frames(&self) -> bool {
        !self.debug_build
    }

    /// Whether the run counts as failed. `crashes_only` is how CI judges:
    /// everything else is reported only.
    pub(super) fn fails(&self, crashes_only: bool) -> bool {
        self.list
            .iter()
            .any(|f| !crashes_only || f.kind.ends_the_app())
    }

    pub(super) fn report(&self) -> String {
        let build = match self.debug_build {
            true => "debug build: frame times were not judged",
            false => "release build: slow frames are findings",
        };
        let mut out = format!(
            "{build}\ntype steps: {} checked for arriving whole, {} left out\n\
             undo checks: {} back to the checkpoint; redo only: {} after dropped steps, \
             {} after undo past the checkpoint\n\
             saved file compared {} times\n\
             clock steps between two edits: {}, with the autosave due there {} times\n\
             {} different findings",
            self.typed_checked,
            self.typed_skipped.values().sum::<u32>(),
            self.undo_full,
            self.undo_dropped,
            self.undo_rewound,
            self.disk_checks,
            self.waits_between,
            self.saves_between,
            self.list.len()
        );
        if self.dropped > 0 {
            let _ = write!(out, " ({} more were not kept)", self.dropped);
        }
        for f in &self.list {
            let _ = write!(
                out,
                "\n\n[{}] {}\n  seen {} times, first after step {} of seed {}\n  \
                 repeat: jade-debug fuzz --seed {} --runs 1 --steps {}",
                f.kind.label(),
                f.text.replace('\n', "\n    "),
                f.times,
                f.first.step,
                f.first.seed,
                f.first.seed,
                f.first.step.max(1),
            );
            for step in &f.first.trail {
                let _ = write!(out, "\n    {step}");
            }
        }
        section(
            &mut out,
            "type steps left out, by reason",
            &self.typed_skipped,
        );
        section(
            &mut out,
            "writes by steps that are no edit, by what allows them",
            &self.writes,
        );
        section(
            &mut out,
            "steps that changed nothing, by the reason given",
            &self.excuses,
        );
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(seed: u64, step: u32) -> Seen {
        Seen {
            seed,
            step,
            trail: vec!["key up".into()],
        }
    }

    #[test]
    fn findings_that_differ_only_in_numbers_are_one() {
        let mut found = Findings::default();
        assert!(found.add(Kind::Invariant, "line 3 is at y=1.5", || seen(1, 2)));
        assert!(!found.add(Kind::Invariant, "line 41 is at y=20.0", || seen(1, 9)));
        assert!(found.add(Kind::Invariant, "word counts differ", || seen(2, 1)));
        assert_eq!((found.list.len(), found.list[0].times), (2, 2));
        let report = found.report();
        assert!(
            report.contains("seen 2 times, first after step 2 of seed 1"),
            "{report}"
        );
        assert!(
            report.contains("--seed 2 --runs 1 --steps 1\n    key up"),
            "{report}"
        );
    }

    #[test]
    fn a_finding_is_found_again_by_its_kind_and_text_without_numbers() {
        let mut found = Findings::default();
        found.add(Kind::Invariant, "line 3 is wrong", || seen(1, 2));
        let sought = found.list[0].target();
        let mut later = Findings::default();
        later.add(Kind::Typed, "line 3 is wrong", || seen(1, 1));
        assert!(!later.has(&sought), "another kind");
        later.add(Kind::Invariant, "line 41 is wrong", || seen(1, 1));
        assert!(later.has(&sought));
    }

    #[test]
    fn the_report_says_whether_frame_times_count() {
        let mut found = Findings::default();
        assert!(found.judges_frames() && found.report().starts_with("release build"));
        found.debug_build = true;
        assert!(!found.judges_frames() && found.report().starts_with("debug build"));
    }

    #[test]
    fn the_report_counts_the_reasons_given() {
        let mut found = Findings::default();
        assert!(!found.report().contains("by the reason given"));
        found.excuse("nothing to undo");
        found.excuse("nothing to undo");
        assert!(found.report().ends_with("     2  nothing to undo"));
        assert!(!found.fails(false), "a reason is no finding");
    }

    #[test]
    fn the_report_counts_the_allowed_writes_and_the_typed_steps() {
        let mut found = Findings {
            typed_checked: 4,
            ..Default::default()
        };
        (0..9).for_each(|_| found.typed_left_out("composing"));
        found.allowed_write("task checkbox: approved");
        let report = found.report();
        assert!(
            report.contains("type steps: 4 checked for arriving whole, 9 left out"),
            "{report}"
        );
        assert!(report.contains("     9  composing"), "{report}");
        assert!(
            report.ends_with("     1  task checkbox: approved"),
            "{report}"
        );
    }

    #[test]
    fn only_a_crash_or_a_hang_fails_a_crashes_only_run() {
        let mut found = Findings::default();
        assert!(!found.fails(false));
        found.add(Kind::SlowFrame, "slow", || seen(1, 1));
        found.add(Kind::Invariant, "wrong", || seen(1, 1));
        assert!(found.fails(false) && !found.fails(true));
        found.add(Kind::Hang, "no reply", || seen(1, 1));
        assert!(found.fails(true));
    }
}
