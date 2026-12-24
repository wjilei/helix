//! Closed folds belong to a document/view pair, never to the buffer or syntax tree.

use super::Document;
use crate::ViewId;
use helix_core::text_annotations::Conceal;
use helix_core::{line_ending::line_end_char_index, Assoc, ChangeSet, RopeSlice, Selection};

#[derive(Debug, Clone, Default)]
pub(super) struct Folds {
    /// Sorted outermost first. Closed descendants survive reopening a parent.
    closed: Vec<Conceal>,
    visible: Vec<Conceal>,
}

impl Folds {
    fn rebuild(&mut self) {
        self.closed
            .sort_unstable_by_key(|c| (c.range.start, std::cmp::Reverse(c.range.end)));
        self.closed.dedup();
        // Keep a laminar set even for crossing injection/selection ranges. Sorting
        // and a stack make folding an entire large file O(n log n).
        let mut ends = Vec::new();
        self.closed.retain(|fold| {
            while ends.last().is_some_and(|end| *end < fold.range.start) {
                ends.pop();
            }
            if ends.last().is_some_and(|end| *end < fold.range.end) {
                return false;
            }
            ends.push(fold.range.end);
            true
        });
        self.visible.clear();
        for fold in &self.closed {
            if self
                .visible
                .last()
                .is_none_or(|parent| parent.range.end < fold.range.start)
            {
                self.visible.push(fold.clone());
            }
        }
    }

    pub(super) fn reveal(&mut self, selection: &Selection, text: RopeSlice) {
        let len = self.closed.len();
        self.closed.retain(|fold| {
            !selection.iter().any(|r| {
                let cursor = r.cursor(text);
                fold.range.start < cursor && cursor < fold.range.end
            })
        });
        if len != self.closed.len() {
            self.rebuild();
        }
    }

    pub(super) fn apply_changes(&mut self, changes: &ChangeSet) {
        self.closed.retain_mut(|fold| {
            // An edit touching concealed text opens it in every view. Changes
            // elsewhere track the same text, including undo and external edits.
            if changes
                .changes_iter()
                .any(|(start, end, _)| start <= fold.range.end && end >= fold.range.start)
            {
                return false;
            }
            fold.range.start = changes.map_pos(fold.range.start, Assoc::After);
            fold.range.end = changes.map_pos(fold.range.end, Assoc::Before);
            fold.range.start < fold.range.end
        });
        self.rebuild();
    }
}

/// A folding operation applied to each cursor in the current view.
#[derive(Debug, Clone, Copy)]
pub enum FoldAction {
    /// Close the innermost open syntax region containing each cursor.
    Close,
    /// Open the outermost closed region containing each cursor's line.
    Open,
    Toggle,
    /// Fold the lines covered by each selection, keeping its first line visible.
    Selection,
    /// Close all syntax regions, retaining nested closed state.
    CloseAll,
    OpenAll,
}

/// Convert a syntax or selection range to a whole-line conceal. The final line
/// ending is kept, so the next document line starts a new display row.
fn conceal(text: RopeSlice, start_line: usize, end_line: usize) -> Option<Conceal> {
    (start_line < end_line)
        .then(|| Conceal {
            range: line_end_char_index(&text, start_line)..line_end_char_index(&text, end_line),
        })
        .filter(|c| c.range.start < c.range.end)
}

impl Document {
    pub fn folded_ranges(&self, view: ViewId) -> &[Conceal] {
        self.view_data
            .get(&view)
            .map_or(&[], |state| &state.folds.visible)
    }

    /// Change folding without modifying document text or undo history.
    pub fn fold(&mut self, view: ViewId, action: FoldAction) {
        let text = self.text.slice(..);
        let selection = self.selection(view).clone();
        let candidates: Vec<_> = if matches!(
            action,
            FoldAction::Close | FoldAction::Toggle | FoldAction::CloseAll
        ) {
            self.syntax
                .as_ref()
                .map(|syntax| {
                    if matches!(action, FoldAction::CloseAll) {
                        syntax.fold_ranges(text, &self.syn_loader.load(), ..)
                    } else {
                        selection
                            .iter()
                            .flat_map(|range| {
                                let line = text.char_to_line(range.cursor(text));
                                let bytes = text.line_to_byte(line)..text.line_to_byte(line + 1);
                                syntax.fold_ranges(
                                    text,
                                    &self.syn_loader.load(),
                                    bytes.start as u32..bytes.end as u32,
                                )
                            })
                            .collect()
                    }
                })
                .unwrap_or_default()
                .into_iter()
                .filter_map(|fold| {
                    if fold.range.is_empty() {
                        return None;
                    }
                    let start_line = text.char_to_line(fold.range.start);
                    let Some(end) = fold.closing_delimiter else {
                        return conceal(text, start_line, text.char_to_line(fold.range.end - 1));
                    };
                    let start = line_end_char_index(&text, start_line);
                    (text.char_to_line(end) > start_line && start < end)
                        .then_some(Conceal { range: start..end })
                })
                .collect()
        } else {
            Vec::new()
        };
        let state = self.view_data.entry(view).or_default();
        match action {
            FoldAction::OpenAll => state.folds = Folds::default(),
            FoldAction::CloseAll => {
                state.folds.closed.extend(candidates);
                state.folds.rebuild();
            }
            _ => {
                // Resolve all cursors against one snapshot. Two cursors on the
                // same fold must toggle it once, rather than undo each other.
                let mut close = Vec::new();
                let mut open = Vec::new();
                for range in &selection {
                    let cursor = range.cursor(text);
                    let line = text.char_to_line(cursor);
                    let closed = state
                        .folds
                        .visible
                        .iter()
                        .find(|c| {
                            text.char_to_line(c.range.start) <= line
                                && line <= text.char_to_line(c.range.end)
                        })
                        .cloned();
                    if let Some(closed) = closed
                        .as_ref()
                        .filter(|_| matches!(action, FoldAction::Open | FoldAction::Toggle))
                    {
                        open.push(closed.clone());
                        continue;
                    }
                    match action {
                        FoldAction::Selection => {
                            let (start, end) = range.line_range(text);
                            if let Some(fold) = conceal(text, start, end) {
                                close.push(fold);
                            }
                        }
                        FoldAction::Close | FoldAction::Toggle => {
                            let candidate = candidates
                                .iter()
                                .filter(|candidate| {
                                    let contains_cursor = text.char_to_line(candidate.range.start)
                                        <= line
                                        && line <= text.char_to_line(candidate.range.end);
                                    let encloses_closed = closed.as_ref().is_none_or(|closed| {
                                        candidate.range.start <= closed.range.start
                                            && candidate.range.end >= closed.range.end
                                    });
                                    contains_cursor
                                        && encloses_closed
                                        && !state.folds.closed.contains(candidate)
                                })
                                .min_by_key(|candidate| {
                                    candidate.range.end - candidate.range.start
                                });
                            if let Some(candidate) = candidate {
                                close.push(candidate.clone());
                            }
                        }
                        _ => {}
                    }
                }
                state.folds.closed.retain(|fold| !open.contains(fold));
                state.folds.closed.extend(close);
                state.folds.rebuild();
            }
        }
        // Closing a region moves any hidden cursors to its visible header.
        // Retain other selections and the primary range in multi-cursor mode.
        let selection = selection.transform(|range| {
            let cursor = range.cursor(text);
            if let Some(fold) = state
                .folds
                .visible
                .iter()
                .find(|c| c.range.start < cursor && cursor < c.range.end)
            {
                let header = text.line_to_char(text.char_to_line(fold.range.start));
                helix_core::Range::point(header)
            } else {
                range
            }
        });
        // A viewport anchored inside a newly closed fold must use its header too.
        if let Some(fold) = state
            .folds
            .visible
            .iter()
            .find(|c| c.range.contains(&state.view_position.anchor))
        {
            state.view_position.anchor = text.line_to_char(text.char_to_line(fold.range.start));
            state.view_position.vertical_offset = 0;
        }
        self.set_selection(view, selection);
    }
}
