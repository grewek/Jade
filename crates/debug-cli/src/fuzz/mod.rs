//! `jade-debug fuzz`: random but repeatable input to a headless app, checked
//! after every step (#140). The same seed does the same things.

mod actions;
mod app;
mod effects;
#[cfg(test)]
mod fault_tests;
mod findings;
mod rng;
mod run;
mod scenario;
mod script;
mod shrink;
mod typed;
mod waits;
mod writes;

use std::path::{Path, PathBuf};

use crate::launch;

const DEFAULT_RUNS: u32 = 5;
const DEFAULT_STEPS: u32 = 200;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct FuzzArgs {
    /// The first run's seed; each later run takes the next number.
    seed: u64,
    runs: u32,
    steps: u32,
    bin: Option<PathBuf>,
    /// Only a crash or a hang fails; everything else is just reported.
    crashes_only: bool,
    /// Print every step as it is taken.
    trace: bool,
    /// Shorten the first finding whose text holds this, instead of reporting.
    shrink: Option<String>,
}

pub(crate) fn parse_args(words: &[String]) -> Result<FuzzArgs, String> {
    let mut args = FuzzArgs {
        seed: 1,
        runs: DEFAULT_RUNS,
        steps: DEFAULT_STEPS,
        bin: None,
        crashes_only: false,
        trace: false,
        shrink: None,
    };
    let mut words = words.iter();
    while let Some(flag) = words.next() {
        let mut value = || words.next().ok_or_else(|| format!("{flag} needs a value"));
        let number = |text: &String| {
            text.parse::<u64>()
                .map_err(|_| format!("{flag}: {text:?} is not a number"))
        };
        let count = |text: &String| {
            number(text).and_then(|n| {
                u32::try_from(n)
                    .ok()
                    .filter(|&n| n > 0)
                    .ok_or_else(|| format!("{flag}: {n} is out of range"))
            })
        };
        match flag.as_str() {
            "--seed" => args.seed = number(value()?)?,
            "--runs" => args.runs = count(value()?)?,
            "--steps" => args.steps = count(value()?)?,
            "--bin" => args.bin = Some(value()?.into()),
            "--crashes-only" => args.crashes_only = true,
            "--trace" => args.trace = true,
            "--shrink" => args.shrink = Some(value()?.clone()),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(args)
}

/// Runs the fuzzer and prints what it found; `Err` when that fails the run.
pub(crate) fn fuzz(args: FuzzArgs) -> Result<(), String> {
    let bin = launch::find_app(args.bin.clone())?;
    println!("app: {}", bin.display());
    if let Some(text) = &args.shrink {
        return shrink_one(&bin, &args, text);
    }
    let mut findings = findings::Findings::default();
    let mut broken = Ok(());
    for index in 0..args.runs {
        let seed = args.seed.wrapping_add(u64::from(index));
        let how = run::How {
            trace: args.trace,
            ..Default::default()
        };
        let script = script::Script::from_seed(seed, args.steps);
        broken = run::run(&bin, seed, &script, how, &mut findings).map(drop);
        if broken.is_err() {
            break;
        }
        eprintln!("seed {seed} done ({} of {})", index + 1, args.runs);
    }
    // Also after the fuzzer failed: what it found until then still counts.
    println!("{}", findings.report());
    broken?;
    if findings.fails(args.crashes_only) {
        return Err("the fuzzer found faults".into());
    }
    Ok(())
}

/// Looks through the seeds for a finding whose text holds `text`, shortens
/// the run that showed it, and prints what is left.
fn shrink_one(bin: &Path, args: &FuzzArgs, text: &str) -> Result<(), String> {
    for index in 0..args.runs {
        let seed = args.seed.wrapping_add(u64::from(index));
        let script = script::Script::from_seed(seed, args.steps);
        let mut findings = findings::Findings::default();
        let quiet = run::How {
            quiet: true,
            ..Default::default()
        };
        run::run(bin, seed, &script, quiet, &mut findings)?;
        let Some(found) = findings.list.iter().find(|f| f.text.contains(text)) else {
            eprintln!("seed {seed}: no such finding");
            continue;
        };
        // How long a frame takes is not the script's doing alone.
        if found.kind == findings::Kind::SlowFrame {
            return Err("a slow frame does not repeat reliably enough to shorten".into());
        }
        println!("seed {seed}: shortening: {}", found.text);
        let sought = found.target();
        let until = run::How {
            until: Some(&sought),
            ..quiet
        };
        let shrunk = shorten(bin, seed, script, until)?;
        println!("{}", shrunk.describe());
        confirm(bin, seed, &shrunk.script, until)?;
        let (kind, text) = (found.kind, &found.text);
        match as_scenario(bin, seed, &shrunk.script, (kind, text), until)? {
            Ok(toml) => println!(
                "\ncatalog scenario (the finding shows in the fuzzer; the catalog run is \
                 the proof):\n\n{toml}"
            ),
            Err(why) => println!("\nno catalog scenario, only the steps above: {why}"),
        }
        return Ok(());
    }
    Err(format!("no seed showed a finding with {text:?}"))
}

/// Shortens `script`, which has to show the finding `how` runs until: every
/// try is a run of its own, on a new app.
fn shorten(
    bin: &Path,
    seed: u64,
    mut script: script::Script,
    how: run::How<'_>,
) -> Result<shrink::Shrunk, String> {
    let sought = how.until.ok_or("nothing to look for")?;
    // What came after the finding played no part in it.
    let ran = run::run(bin, seed, &script, how, &mut findings::Findings::default())?;
    script.steps.truncate(ran.taken);
    shrink::shrink(script, sought.can_be_expected(), |trial| {
        let mut seen = findings::Findings::default();
        run::run(bin, seed, trial, how, &mut seen)?;
        Ok(seen.has(sought))
    })
}

/// The scenario file for `script`, or why the catalog cannot hold the run:
/// the script is rewritten in the catalog's steps, which clicks lines and
/// columns, and has to show the finding again.
fn as_scenario(
    bin: &Path,
    seed: u64,
    script: &script::Script,
    (kind, text): (findings::Kind, &str),
    until: run::How<'_>,
) -> Result<Result<String, String>, String> {
    if let Err(why) = scenario::can_expect(kind, text) {
        return Ok(Err(why.into()));
    }
    let noting = run::How {
        note: true,
        ..until
    };
    let ran = run::run(
        bin,
        seed,
        script,
        noting,
        &mut findings::Findings::default(),
    )?;
    let mut rewritten = match scenario::rewrite(script, &ran.noted) {
        Ok(rewritten) => rewritten,
        Err(why) => return Ok(Err(why.into())),
    };
    let mut seen = findings::Findings::default();
    let ran = run::run(bin, seed, &rewritten, noting, &mut seen)?;
    let sought = until.until.ok_or("nothing to look for")?;
    // Its numbers are this script's, not those of the run it was found in.
    let Some(shown) = seen.get(sought) else {
        return Ok(Err(
            "the finding does not show with the catalog's steps: lines and columns \
             do not stand in for what the run did"
                .into(),
        ));
    };
    if ran.noted.contains(&scenario::Noted::Helped) {
        return Ok(Err("a place in the text could not be clicked".into()));
    }
    // An undo before the last one may be where it shows.
    rewritten.steps.truncate(ran.taken);
    Ok(scenario::render(seed, &shown.text, &rewritten).map_err(str::to_owned))
}

/// Runs the shortened script once more and prints what the app answered.
fn confirm(
    bin: &Path,
    seed: u64,
    script: &script::Script,
    until: run::How<'_>,
) -> Result<(), String> {
    let mut seen = findings::Findings::default();
    run::run(bin, seed, script, until, &mut seen)?;
    let sought = until.until.ok_or("nothing to look for")?;
    let Some(found) = seen.get(sought) else {
        return Err("the shortened run did not show the finding again: it is not stable".into());
    };
    // Not the report: its command to repeat is for a seed's run, not this one.
    println!("\nthe app's answers in the shortened run:");
    for step in &found.first.trail {
        println!("    {step}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(words: &str) -> Result<FuzzArgs, String> {
        let words: Vec<String> = words.split_whitespace().map(str::to_owned).collect();
        parse_args(&words)
    }

    #[test]
    fn flags_set_their_values_and_the_rest_stay_default() {
        let args = parse("--seed 9 --steps 30 --crashes-only").unwrap();
        assert_eq!(
            (
                args.seed,
                args.runs,
                args.steps,
                args.crashes_only,
                args.trace
            ),
            (9, DEFAULT_RUNS, 30, true, false)
        );
    }

    #[test]
    fn bad_values_are_refused() {
        for bad in [
            "--seed",
            "--runs 0",
            "--steps x",
            "--steps 99999999999",
            "--fast",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
