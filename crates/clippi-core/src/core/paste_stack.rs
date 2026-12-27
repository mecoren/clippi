//! Paste stack: ordered queue of clipboard item ids with single-level undo.
//!
//! Pure state machine shared by the UI; item lookup/pasting stays in AppState.

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PasteStack {
    items: Vec<i64>,
    undo_snapshot: Option<Vec<i64>>,
}

impl PasteStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn items(&self) -> &[i64] {
        &self.items
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn snapshot(&mut self) {
        self.undo_snapshot = Some(self.items.clone());
    }

    /// Append an item; duplicate ids are ignored.
    pub fn push(&mut self, id: i64) -> bool {
        if self.items.contains(&id) {
            return false;
        }
        self.snapshot();
        self.items.push(id);
        true
    }

    /// Remove an item; returns true when it was present.
    pub fn remove(&mut self, id: i64) -> bool {
        let Some(index) = self.items.iter().position(|&item| item == id) else {
            return false;
        };
        self.snapshot();
        self.items.remove(index);
        true
    }

    /// Move an item one slot up (-1) or down (+1). Returns true when moved.
    pub fn move_by(&mut self, id: i64, delta: isize) -> bool {
        let Some(index) = self.items.iter().position(|&item| item == id) else {
            return false;
        };
        let Some(target) = index.checked_add_signed(delta) else {
            return false;
        };
        if target >= self.items.len() || target == index {
            return false;
        }
        self.snapshot();
        self.items.swap(index, target);
        true
    }

    /// Pop the first item for sequential pasting. The pop itself is undoable.
    pub fn pop_next(&mut self) -> Option<i64> {
        if self.items.is_empty() {
            return None;
        }
        self.snapshot();
        Some(self.items.remove(0))
    }

    /// Restore the state before the last mutation.
    pub fn undo(&mut self) -> bool {
        match self.undo_snapshot.take() {
            Some(items) => {
                self.items = items;
                true
            }
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PasteStack;

    #[test]
    fn push_remove_and_duplicate_guard() {
        let mut stack = PasteStack::new();
        assert!(stack.push(1));
        assert!(stack.push(2));
        assert!(!stack.push(2));
        assert!(stack.remove(1));
        assert!(!stack.remove(1));
        assert_eq!(stack.items(), &[2]);
    }

    #[test]
    fn move_up_down_clamps_at_edges() {
        let mut stack = PasteStack::new();
        for id in 1..=3 {
            stack.push(id);
        }
        assert!(stack.move_by(2, -1));
        assert_eq!(stack.items(), &[2, 1, 3]);
        assert!(!stack.move_by(2, -1));
        assert!(stack.move_by(2, 1));
        assert_eq!(stack.items(), &[1, 2, 3]);
        assert!(!stack.move_by(3, 1));
    }

    #[test]
    fn sequential_paste_pops_in_order_and_undo_restores() {
        let mut stack = PasteStack::new();
        for id in 10..20 {
            stack.push(id);
        }
        let popped: Vec<_> = (0..3).filter_map(|_| stack.pop_next()).collect();
        assert_eq!(popped, vec![10, 11, 12]);
        assert_eq!(stack.items(), &(13..20).collect::<Vec<_>>());
        assert!(stack.undo());
        assert_eq!(stack.items(), &(12..20).collect::<Vec<_>>());
        assert!(!stack.undo());
    }
}
