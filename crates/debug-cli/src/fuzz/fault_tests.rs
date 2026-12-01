//! The proof that the fuzzer's checks fire (#186): the app is given one bug at
//! a time, and the run has to report it. Needs a `jade-app` built with
//! `--features debug-socket` (a debug build), named by `JADE_APP_BIN`, and a Vulkan adapter:
//! `cargo test -p jade-debug-cli -- --ignored` (no name filter: one that matches
//! nothing passes).

use std::path::PathBuf;

use jade_debug_protocol::Fault;

use super::actions::Step;
use super::findings::{Findings, Kind};
use super::run;
use super::script::Script;

/// A run that reports nothing by itself, long enough to meet every kind of step.
const SEED: u64 = 51;
const STEPS: u32 = 60;

/// What the fuzzer has to say about each fault: one line per check, so that a
/// check taken out of the fuzzer leaves its line unreported.
const EXPECTED: &[(Fault, Kind, &str)] = &[
    (Fault::DropKey, Kind::Effect, "left was not consumed"),
    (
        Fault::DropTypedChar,
        Kind::Typed,
        "not the old text with the typed text",
    ),
    (
        Fault::LoseText,
        Kind::Effect,
        "nothing consumed the typed text",
    ),
    (Fault::WriteOnMove, Kind::Write, "key right"),
    (Fault::UndoSkips, Kind::Undo, "undo did not give back"),
    (Fault::RedoDead, Kind::Undo, "redo did not give back"),
    (
        Fault::DeadBackspace,
        Kind::Effect,
        "key backspace changed nothing and gave no reason",
    ),
    (
        Fault::SaveAltered,
        Kind::Disk,
        "the file differs from the editor",
    ),
    (
        Fault::SaveStale,
        Kind::Disk,
        "the file differs from the editor",
    ),
    (Fault::LoseFocus, Kind::Focus, "the editor lost the focus"),
    (Fault::BrokenInvariant, Kind::Invariant, "injected fault"),
    (Fault::SlowFrame, Kind::SlowFrame, "a frame took"),
    (
        Fault::IgnoreResize,
        Kind::Effect,
        "a resize did not give the window its size",
    ),
    (
        Fault::PointerLost,
        Kind::Effect,
        "a press reached no named element",
    ),
    (
        Fault::PointerLost,
        Kind::Effect,
        "a move or release reached no named element",
    ),
    (
        Fault::PointerLost,
        Kind::Effect,
        "a scroll reached no named element",
    ),
    (
        Fault::UnclaimedPress,
        Kind::Effect,
        "the editor did not take a press",
    ),
    (
        Fault::StuckScroll,
        Kind::Effect,
        "a scroll did not move the note and gave no reason",
    ),
    (Fault::Panic, Kind::Crash, "injected fault: panic"),
    (Fault::Hang, Kind::Hang, "no reply from the UI thread"),
];

fn app() -> PathBuf {
    let path = std::env::var_os("JADE_APP_BIN").expect(
        "set JADE_APP_BIN to a jade-app built with --features debug-socket: \
         without the app nothing is proven",
    );
    // A test runs in its package's folder.
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn fuzz(fault: Option<Fault>) -> Findings {
    let mut findings = Findings::default();
    let how = run::How {
        fault,
        ..Default::default()
    };
    let script = Script::from_seed(SEED, STEPS);
    run::run(&app(), SEED, &script, how, &mut findings)
        .unwrap_or_else(|why| panic!("{fault:?}: the fuzzer failed: {why}"));
    findings
}

fn reports(findings: &Findings, kind: Kind, text: &str) -> bool {
    findings
        .list
        .iter()
        .any(|f| f.kind == kind && f.text.contains(text))
}

#[test]
#[ignore = "needs the app and a Vulkan adapter; CI runs it"]
fn every_fault_is_reported_and_none_without_one() {
    let clean = fuzz(None);
    // A release app has its real frame times judged, so how busy the machine is
    // would decide whether the run without a fault is clean.
    assert!(clean.debug_build, "JADE_APP_BIN has to be a debug build");
    for &(_, kind, text) in EXPECTED {
        assert!(
            !reports(&clean, kind, text),
            "without a fault: {text}\n{}",
            clean.report()
        );
    }
    let mut missing = Vec::new();
    let mut last: Option<(Fault, Findings)> = None;
    for &(fault, kind, text) in EXPECTED {
        if last.as_ref().is_none_or(|(ran, _)| *ran != fault) {
            last = Some((fault, fuzz(Some(fault))));
        }
        let (_, findings) = last.as_ref().expect("just set");
        if !reports(findings, kind, text) {
            missing.push(format!("{fault:?}: no {text:?} in\n{}", findings.report()));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n\n"));
}

/// A crash ends the app, so shortening one needs every try to start anew and
/// to find the crash again. This fault stops the app at the first input after
/// it is armed, so one input is all that can be left.
#[test]
#[ignore = "needs the app and a Vulkan adapter; CI runs it"]
fn a_crash_is_shortened_to_the_input_that_sets_it_off() {
    let app = app();
    let script = Script::from_seed(SEED, STEPS);
    let armed = run::How {
        fault: Some(Fault::Panic),
        quiet: true,
        ..Default::default()
    };
    let mut findings = Findings::default();
    run::run(&app, SEED, &script, armed, &mut findings).unwrap();
    let crash = findings.list.iter().find(|f| f.kind == Kind::Crash);
    let sought = crash.expect("the fault crashes the app").target();
    let until = run::How {
        until: Some(&sought),
        ..armed
    };

    let shrunk = super::shorten(&app, SEED, script, until).unwrap();

    let left = shrunk.describe();
    assert!(!shrunk.cut_short, "{left}");
    assert!(shrunk.script.blocks.is_empty(), "{left}");
    let [step] = shrunk.script.steps.as_slice() else {
        panic!("more than one step is left: {left}");
    };
    // A wait or a resize sends no input, so neither could have set it off.
    assert!(
        !matches!(step, Step::Wait(_) | Step::Resize(..) | Step::Checkpoint),
        "{left}"
    );
    if let Step::Type(text) | Step::Paste(text) = step {
        assert_eq!(text.chars().count(), 1, "{left}");
    }
    let mut again = Findings::default();
    run::run(&app, SEED, &shrunk.script, until, &mut again).unwrap();
    assert!(reports(&again, Kind::Crash, "injected fault: panic"));
}
