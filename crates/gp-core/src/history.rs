use crate::{
    buffer::Rect,
    color::Rgba,
    sprite::{CelDataId, Structure},
};

/// Who made an edit. Agents get their own owner so a whole session can be reviewed or undone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    User,
    Agent(u32),
}

#[derive(Clone, Debug)]
pub struct PixelPatch {
    pub data: CelDataId,
    pub rect: Rect,
    pub before: Vec<Rgba>,
    pub after: Vec<Rgba>,
}

/// Tile cells changed in one tilemap cel: (cell index, before, after).
#[derive(Clone, Debug)]
pub struct TilePatch {
    pub data: CelDataId,
    pub cells: Vec<(usize, u32, u32)>,
}

#[derive(Clone, Debug)]
pub enum Change {
    Pixels(PixelPatch),
    Tiles(TilePatch),
    Structure { before: Box<Structure>, after: Box<Structure> },
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub owner: Owner,
    pub label: String,
    pub changes: Vec<Change>,
}

/// Undo/redo stacks with nestable transactions. Applying entries is done by `Document`.
#[derive(Debug)]
pub struct History {
    undo: Vec<Entry>,
    redo: Vec<Entry>,
    open: Option<Entry>,
    depth: u32,
    pub limit: usize,
}

impl Default for History {
    fn default() -> Self {
        Self { undo: Vec::new(), redo: Vec::new(), open: None, depth: 0, limit: 500 }
    }
}

impl History {
    /// Starts a transaction. Nested `begin` calls fold into the outermost one.
    pub fn begin(&mut self, owner: Owner, label: &str) {
        if self.depth == 0 {
            self.open = Some(Entry { owner, label: label.to_owned(), changes: Vec::new() });
        }
        self.depth += 1;
    }

    pub fn commit(&mut self) {
        if self.depth == 0 {
            return;
        }
        self.depth -= 1;
        if self.depth == 0
            && let Some(entry) = self.open.take()
            && !entry.changes.is_empty()
        {
            self.push(entry);
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.depth > 0
    }

    pub fn record(&mut self, owner: Owner, label: &str, change: Change) {
        match &mut self.open {
            Some(e) => e.changes.push(change),
            None => self.push(Entry { owner, label: label.to_owned(), changes: vec![change] }),
        }
    }

    fn push(&mut self, entry: Entry) {
        self.undo.push(entry);
        self.redo.clear();
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    pub fn pop_undo(&mut self) -> Option<Entry> {
        self.undo.pop()
    }

    pub fn push_redo(&mut self, e: Entry) {
        self.redo.push(e);
    }

    pub fn pop_redo(&mut self) -> Option<Entry> {
        self.redo.pop()
    }

    /// Re-pushes an entry that was redone (does not clear the redo stack).
    pub fn push_undone_back(&mut self, e: Entry) {
        self.undo.push(e);
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_label(&self) -> Option<&str> {
        self.undo.last().map(|e| e.label.as_str())
    }

    pub fn redo_label(&self) -> Option<&str> {
        self.redo.last().map(|e| e.label.as_str())
    }

    /// Entries oldest-first, for the history panel.
    pub fn entries(&self) -> &[Entry] {
        &self.undo
    }
}
