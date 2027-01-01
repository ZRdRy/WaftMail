//! Per-field undo for plain text. IME candidates form one edit, from the first mark to commit.

use std::collections::VecDeque;
use std::ops::Range;

pub struct Snapshot {
    pub text: String,
    pub selected: Range<usize>,
    pub reversed: bool,
}

#[derive(Default)]
pub struct History {
    edits: VecDeque<Snapshot>,
    bytes: usize,
}

impl History {
    pub fn record(&mut self, text: &str, selected: &Range<usize>, reversed: bool) {
        // Limit both small edits and large pasted signatures. Always allow the last edit.
        while self.edits.len() >= 50 || self.bytes + text.len() > 1024 * 1024 {
            let Some(oldest) = self.edits.pop_front() else { break };
            self.bytes -= oldest.text.len();
        }
        self.edits.push_back(Snapshot { text: text.to_owned(), selected: selected.clone(), reversed });
        self.bytes += text.len();
    }

    pub fn can_undo(&self, current: &str) -> bool {
        self.edits.iter().rev().any(|edit| edit.text != current)
    }

    pub fn undo(&mut self, current: &str) -> Option<Snapshot> {
        // A cancelled composition can leave the text exactly as it started.
        while let Some(edit) = self.edits.pop_back() {
            self.bytes -= edit.text.len();
            if edit.text != current {
                return Some(edit);
            }
        }
        None
    }
}
