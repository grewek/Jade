//! Makes a finding's run as short as it can (#140): steps, blocks of the start
//! note and characters of typed texts are taken away, and each time the app is
//! started again to see whether the same finding still shows. Needs a finding
//! that repeats. For a finding the catalog can hold, it also tries shapes the
//! catalog can say: a click for a press, the button let go early, and a click
//! with one click and no modifiers.

use std::fmt::Write as _;

use jade_debug_protocol::Modifiers;

use super::actions::Step;
use super::script::Script;

/// Most replays one finding gets. What is left then is still a repro, only not
/// the shortest.
const MAX_REPLAYS: u32 = 1500;
/// Most rounds over steps, note and texts: one part can free another.
const MAX_ROUNDS: u32 = 4;

#[derive(Debug)]
pub(super) struct Shrunk {
    pub script: Script,
    pub replays: u32,
    /// The replays ran out before nothing more could be taken away.
    pub cut_short: bool,
}

/// Delta debugging: takes ever smaller chunks out of `items` while `keeps`
/// says the rest still does. Ends when no single item can go, or `left` is 0.
fn reduce<T: Clone>(
    mut items: Vec<T>,
    left: &mut u32,
    mut keeps: impl FnMut(&[T]) -> Result<bool, String>,
) -> Result<Vec<T>, String> {
    let mut chunk = items.len().div_ceil(2);
    // Every pass either takes something away or halves the chunk.
    while chunk > 0 && !items.is_empty() {
        let mut taken = false;
        let mut start = 0;
        while start < items.len() && *left > 0 {
            let end = items.len().min(start + chunk);
            let rest = [&items[..start], &items[end..]].concat();
            *left -= 1;
            if keeps(&rest)? {
                items = rest;
                taken = true;
            } else {
                start = end;
            }
        }
        if *left == 0 {
            break;
        }
        if !taken {
            chunk /= 2;
        }
        chunk = chunk.min(items.len());
    }
    Ok(items)
}

fn typed_text(step: &mut Step) -> Option<&mut String> {
    match step {
        Step::Type(text) | Step::Paste(text) => Some(text),
        _ => None,
    }
}

/// Shortens the text of each typing step, never to nothing.
fn reduce_texts(
    script: &mut Script,
    left: &mut u32,
    replay: &mut impl FnMut(&Script) -> Result<bool, String>,
) -> Result<(), String> {
    for index in 0..script.steps.len() {
        let Some(text) = typed_text(&mut script.steps[index]) else {
            continue;
        };
        let chars: Vec<char> = text.chars().collect();
        let mut trial = script.clone();
        let kept = reduce(chars, left, |rest| {
            if rest.is_empty() {
                return Ok(false);
            }
            if let Some(text) = typed_text(&mut trial.steps[index]) {
                *text = rest.iter().collect();
            }
            replay(&trial)
        })?;
        if let Some(text) = typed_text(&mut script.steps[index]) {
            *text = kept.into_iter().collect();
        }
    }
    Ok(())
}

/// What a press, with the steps up to its release, can be but is no drag: a
/// click, or the button let go at once. Moves go, as a click has none.
fn gestures_without_a_drag(steps: &[Step], press: usize) -> [Vec<Step>; 2] {
    let Step::Press(at) = steps[press] else {
        return [Vec::new(), Vec::new()];
    };
    let release = steps[press..]
        .iter()
        .position(|step| *step == Step::Release)
        .map(|offset| press + offset);
    let held = &steps[press + 1..release.unwrap_or(steps.len())];
    let after = release.map_or(&[][..], |release| &steps[release + 1..]);
    let between: Vec<Step> = held
        .iter()
        .filter(|step| !matches!(step, Step::Move(_)))
        .cloned()
        .collect();
    let with = |first: &[Step]| [&steps[..press], first, &between, after].concat();
    let click = Step::Click {
        at,
        count: 1,
        modifiers: Modifiers::default(),
    };
    [with(&[click]), with(&[Step::Press(at), Step::Release])]
}

/// A click with fewer clicks and no modifiers: both at once, then each alone.
fn plainer_clicks(step: &Step) -> Vec<Step> {
    let Step::Click {
        at,
        count,
        modifiers,
    } = *step
    else {
        return Vec::new();
    };
    let plain = |count, modifiers| Step::Click {
        at,
        count,
        modifiers,
    };
    let none = Modifiers::default();
    let mut options = vec![plain(1, none), plain(1, modifiers), plain(count, none)];
    options.retain(|option| option != step);
    options.dedup();
    options
}

/// Tries each press as a click, then as one that is let go at once, and each
/// click with fewer clicks and no modifiers; the first that still shows the
/// finding stays. Once, after the rest: taking steps away would take the
/// release out again.
fn simplify_gestures(
    script: &mut Script,
    left: &mut u32,
    replay: &mut impl FnMut(&Script) -> Result<bool, String>,
) -> Result<(), String> {
    let mut at = 0;
    while at < script.steps.len() {
        let options: Vec<Vec<Step>> = match &script.steps[at] {
            Step::Press(_) => gestures_without_a_drag(&script.steps, at).into(),
            click @ Step::Click { .. } => plainer_clicks(click)
                .into_iter()
                .map(|option| [&script.steps[..at], &[option], &script.steps[at + 1..]].concat())
                .collect(),
            _ => Vec::new(),
        };
        for steps in options {
            if *left == 0 {
                return Ok(());
            }
            *left -= 1;
            let trial = Script {
                blocks: script.blocks.clone(),
                steps,
            };
            if replay(&trial)? {
                *script = trial;
                break;
            }
        }
        at += 1;
    }
    Ok(())
}

/// The shortest script found that `replay` still accepts, which says whether the
/// finding shows in a run of a script. `script` itself has to be accepted. With
/// `for_the_catalog`, presses are made clicks where that keeps the finding.
pub(super) fn shrink(
    mut script: Script,
    for_the_catalog: bool,
    mut replay: impl FnMut(&Script) -> Result<bool, String>,
) -> Result<Shrunk, String> {
    let mut left = MAX_REPLAYS;
    for _ in 0..MAX_ROUNDS {
        let before = script.clone();
        let blocks = script.blocks.clone();
        script.steps = reduce(script.steps, &mut left, |steps| {
            replay(&Script {
                blocks: blocks.clone(),
                steps: steps.to_vec(),
            })
        })?;
        let steps = script.steps.clone();
        script.blocks = reduce(script.blocks, &mut left, |blocks| {
            replay(&Script {
                blocks: blocks.to_vec(),
                steps: steps.clone(),
            })
        })?;
        reduce_texts(&mut script, &mut left, &mut replay)?;
        if script == before || left == 0 {
            break;
        }
    }
    if for_the_catalog {
        simplify_gestures(&mut script, &mut left, &mut replay)?;
    }
    Ok(Shrunk {
        script,
        replays: MAX_REPLAYS - left,
        cut_short: left == 0,
    })
}

impl Shrunk {
    pub(super) fn describe(&self) -> String {
        let mut out = format!("{} replays", self.replays);
        if self.cut_short {
            out.push_str(" (all there are: this may not be the shortest)");
        }
        let _ = write!(out, "\nnote: {:?}\nsteps:", self.script.note());
        for (number, step) in self.script.steps.iter().enumerate() {
            let _ = write!(out, "\n  {}. {step}", number + 1);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::super::actions::{Across, Spot};
    use super::*;

    fn typed(text: &str) -> Step {
        Step::Type(text.to_owned())
    }

    #[test]
    fn reducing_keeps_just_what_is_needed() {
        let mut left = 1000;
        let kept = reduce((0..100).collect(), &mut left, |rest| {
            Ok(rest.contains(&7) && rest.contains(&63))
        });
        assert_eq!(kept.unwrap(), [7, 63]);
        let none = reduce(vec![1, 2, 3], &mut left, |_| Ok(true));
        assert!(none.unwrap().is_empty());
    }

    #[test]
    fn steps_blocks_and_typed_characters_go() {
        let script = Script {
            blocks: vec!["one", "two", "three"],
            steps: vec![
                Step::Key("left"),
                typed("ab|cd"),
                Step::Release,
                Step::Checkpoint,
                Step::Key("up"),
            ],
        };
        // The fault: a pipe typed in a note that has "two", then a checkpoint.
        let shrunk = shrink(script, false, |trial: &Script| {
            let pipe = trial
                .steps
                .iter()
                .position(|s| matches!(s, Step::Type(t) if t.contains('|')));
            let after = |at| trial.steps[at..].contains(&Step::Checkpoint);
            Ok(trial.blocks.contains(&"two") && pipe.is_some_and(after))
        })
        .unwrap();
        assert_eq!(shrunk.script.blocks, ["two"]);
        assert_eq!(shrunk.script.steps, [typed("|"), Step::Checkpoint]);
        assert!(!shrunk.cut_short && shrunk.replays > 0);
    }

    fn press() -> Step {
        Step::Press(Spot {
            x: Across::Share(1),
            y: 1,
        })
    }

    #[test]
    fn a_press_becomes_a_click_where_the_finding_still_shows() {
        let script = Script {
            blocks: vec!["a"],
            steps: vec![
                press(),
                Step::Move(Spot {
                    x: Across::Share(5),
                    y: 5,
                }),
                typed("x"),
                Step::Release,
            ],
        };
        // Whatever starts a gesture before the typing shows it.
        let shows = |trial: &Script| {
            let start = |s: &Step| matches!(s, Step::Press(_) | Step::Click { .. });
            let at = trial.steps.iter().position(|s| matches!(s, Step::Type(_)));
            Ok(at.is_some_and(|at| trial.steps[..at].iter().any(start)))
        };
        let plain = shrink(script.clone(), false, shows).unwrap();
        assert_eq!(plain.script.steps, [press(), typed("x")]);
        let simpler = shrink(script, true, shows).unwrap();
        assert!(matches!(
            simpler.script.steps.as_slice(),
            [Step::Click { count: 1, .. }, Step::Type(_)]
        ));
    }

    #[test]
    fn a_press_is_let_go_early_where_it_must_stay_a_press() {
        let script = Script {
            blocks: vec!["a"],
            steps: vec![press(), typed("x"), Step::Release],
        };
        let only_a_press = |trial: &Script| {
            let at = trial.steps.iter().position(|s| matches!(s, Step::Type(_)));
            Ok(at.is_some_and(|at| {
                trial.steps[..at]
                    .iter()
                    .any(|s| matches!(s, Step::Press(_)))
            }))
        };
        let shrunk = shrink(script.clone(), true, only_a_press).unwrap();
        assert_eq!(shrunk.script.steps, [press(), Step::Release, typed("x")]);
        let never = |trial: &Script| Ok(*trial == script);
        let kept = shrink(script.clone(), true, never).unwrap();
        assert_eq!(kept.script, script);
    }

    #[test]
    fn a_click_loses_its_count_and_modifiers_where_the_finding_still_shows() {
        let at = Spot {
            x: Across::Share(1),
            y: 1,
        };
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        let click = |count, modifiers| Step::Click {
            at,
            count,
            modifiers,
        };
        let script = Script {
            blocks: vec!["a"],
            steps: vec![click(2, shift), typed("x")],
        };
        let plain = Modifiers::default();
        // Needs a click, then the typing, and says nothing of how it clicks.
        let any = |trial: &Script| {
            let [first, Step::Type(_)] = trial.steps.as_slice() else {
                return Ok(false);
            };
            Ok(matches!(first, Step::Click { .. }))
        };
        let all = shrink(script.clone(), true, any).unwrap();
        assert_eq!(all.script.steps, [click(1, plain), typed("x")]);
        let double = |trial: &Script| {
            let first = trial.steps.first();
            let twice = matches!(first, Some(Step::Click { count: 2, .. }));
            Ok(twice && any(trial)?)
        };
        let kept = shrink(script.clone(), true, double).unwrap();
        assert_eq!(kept.script.steps, [click(2, plain), typed("x")]);
        let same = shrink(script, false, any).unwrap();
        assert_eq!(same.script.steps, [click(2, shift), typed("x")]);
    }

    #[test]
    fn a_failing_replay_ends_the_shrinking_with_its_reason() {
        let script = Script {
            blocks: vec!["one"],
            steps: vec![Step::Release],
        };
        let gone = shrink(script, false, |_: &Script| Err("no app".to_owned()));
        assert_eq!(gone.unwrap_err(), "no app");
    }

    #[test]
    fn the_replays_are_bounded() {
        let script = Script {
            blocks: Vec::new(),
            steps: vec![Step::Release; 4000],
        };
        let shrunk = shrink(script, false, |_: &Script| Ok(false)).unwrap();
        assert!(shrunk.cut_short && shrunk.replays == MAX_REPLAYS);
        assert!(shrunk.describe().contains("may not be the shortest"));
    }
}
