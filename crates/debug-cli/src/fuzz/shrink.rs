//! Makes a finding's run as short as it can (#140): steps, blocks of the start
//! note and characters of typed texts are taken away, and each time the app is
//! started again to see whether the same finding still shows. Needs a finding
//! that repeats.

use std::fmt::Write as _;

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

/// The shortest script found that `replay` still accepts, which says whether the
/// finding shows in a run of a script. `script` itself has to be accepted.
pub(super) fn shrink(
    mut script: Script,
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
        let shrunk = shrink(script, |trial: &Script| {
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

    #[test]
    fn a_failing_replay_ends_the_shrinking_with_its_reason() {
        let script = Script {
            blocks: vec!["one"],
            steps: vec![Step::Release],
        };
        let gone = shrink(script, |_: &Script| Err("no app".to_owned()));
        assert_eq!(gone.unwrap_err(), "no app");
    }

    #[test]
    fn the_replays_are_bounded() {
        let script = Script {
            blocks: Vec::new(),
            steps: vec![Step::Release; 4000],
        };
        let shrunk = shrink(script, |_: &Script| Ok(false)).unwrap();
        assert!(shrunk.cut_short && shrunk.replays == MAX_REPLAYS);
        assert!(shrunk.describe().contains("may not be the shortest"));
    }
}
