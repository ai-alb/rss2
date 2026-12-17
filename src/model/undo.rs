//! The undo stack (html `undoStack`): up to 25 labelled states, oldest dropped first.

use std::collections::VecDeque;

const MAX_UNDO: usize = 25;

pub struct History<T> {
    steps: VecDeque<(&'static str, T)>,
}

impl<T> History<T> {
    pub fn new() -> Self {
        Self { steps: VecDeque::new() }
    }

    /// Remembers `state`, the one before the change called `label`.
    pub fn push(&mut self, label: &'static str, state: T) {
        self.steps.push_back((label, state));
        if self.steps.len() > MAX_UNDO {
            self.steps.pop_front();
        }
    }

    /// Takes the newest step off the stack.
    pub fn pop(&mut self) -> Option<(&'static str, T)> {
        self.steps.pop_back()
    }

    /// The remembered states, newest first.
    pub fn newest_first(&mut self) -> impl Iterator<Item = &mut T> {
        self.steps.iter_mut().rev().map(|(_, state)| state)
    }

    /// What the next undo would take back.
    pub fn label(&self) -> Option<&'static str> {
        self.steps.back().map(|&(label, _)| label)
    }

    pub fn clear(&mut self) {
        self.steps.clear();
    }
}
