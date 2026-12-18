//! Un-group and regroup on the sheet (design D70): the rules are in `unit.rs`, this adds the undo step.

use super::sheet::Sheet;
use super::unit;

impl Sheet {
    /// Splits the pair that piece `id` is in. `false`: it was in none, nothing changed and no undo step.
    pub fn ungroup(&mut self, id: u32) -> bool {
        let mut next = self.pieces.clone();
        if !unit::ungroup(&mut next, id) {
            return false;
        }
        self.remember("un-group");
        self.pieces = next;
        true
    }

    /// Splits every pair. `false`: there was none.
    pub fn ungroup_all(&mut self) -> bool {
        let mut next = self.pieces.clone();
        if !unit::ungroup_all(&mut next) {
            return false;
        }
        self.remember("un-group all");
        self.pieces = next;
        true
    }

    /// Pairs piece `id` with its neighbour on the row (`unit::regroup`). Returns the cells of the pair as words
    /// (`R1C1 + R1C2`), or why it cannot be done.
    pub fn regroup(&mut self, id: u32) -> Result<String, &'static str> {
        let mut next = self.pieces.clone();
        let (a, b) = unit::regroup(&mut next, id)?;
        let words = format!("R{}C{} + R{}C{}", next[a].row + 1, next[a].col + 1, next[b].row + 1, next[b].col + 1);
        self.remember("group");
        self.pieces = next;
        Ok(words)
    }
}
