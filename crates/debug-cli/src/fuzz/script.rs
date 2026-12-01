//! What one run does, all chosen before the app starts: the note it opens and
//! its steps. Shrinking takes parts of it away.

use super::actions::{self, Step};
use super::rng::Rng;

/// Steps from one checkpoint to the next: few enough that their undo steps
/// stay well within the app's capped history.
const CHECKPOINT_EVERY: u32 = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Script {
    /// The blocks of the start note.
    pub blocks: Vec<&'static str>,
    pub steps: Vec<Step>,
}

impl Script {
    /// The run of `seed` with `count` random steps, and a checkpoint after
    /// every so many of them and after the last.
    pub(super) fn from_seed(seed: u64, count: u32) -> Self {
        let mut rng = Rng::new(seed);
        let blocks = actions::note(&mut rng);
        let mut held = false;
        let mut steps = Vec::new();
        for number in 1..=count {
            steps.push(actions::step(&mut rng, &mut held));
            if number % CHECKPOINT_EVERY == 0 || number == count {
                steps.push(Step::Checkpoint);
            }
        }
        Self { blocks, steps }
    }

    pub(super) fn note(&self) -> String {
        self.blocks.join("\n\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoints_follow_every_so_many_steps_and_the_last() {
        let script = Script::from_seed(3, 45);
        let at: Vec<usize> = script
            .steps
            .iter()
            .enumerate()
            .filter(|(_, step)| **step == Step::Checkpoint)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(at, [20, 41, 47]);
        assert_eq!(Script::from_seed(3, 40).steps.len(), 42, "no second one");
        // A longer run only goes on from where a shorter one ends.
        let longer = Script::from_seed(3, 60);
        assert_eq!(longer.steps[..41], script.steps[..41]);
    }
}
