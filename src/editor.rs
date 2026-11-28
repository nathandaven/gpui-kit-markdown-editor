use std::{
    cell::RefCell,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

static NEXT_EDITOR_OWNER: AtomicU64 = AtomicU64::new(1);

use gpui::SharedString;

use super::{
    command::CommandError,
    document::{AtomData, BlockContent, DocumentRef, EditorDocument},
    id::BlockId,
    import::parse_document,
    inline::InlineText,
    kind::BlockKind,
    marks::{MarkKind, MarkSet, MarkState},
    position::BlockPosition,
    selection::{BlockSelection, SelectionError},
    step::DetachedBlock,
    transaction::{EditOrigin, Transaction, TransactionBuilder},
    undo::BlockUndoManager,
};
use gpui_kit::base::text::{MarkdownExtensions, MarkdownNode, editor_host::TextMark};

/// Headless editor facade (spike name). Phase 3 wraps this in the
/// `BlockEditorState` entity.
pub struct BlockEditorModel {
    pub(crate) doc: EditorDocument,
    pub(super) owner: u64,
    pub(super) selection_epoch: u64,
    pub(super) source_cache: RefCell<Option<super::SourceSnapshot>>,
    pub(super) prefix_cache: RefCell<Option<super::host::PrefixSnapshot>>,
    pub(crate) selection: BlockSelection,
    /// Toolbar marks at a collapsed caret; cleared when the caret moves.
    pub(crate) stored_marks: Option<TextMark>,
    pub(crate) history: BlockUndoManager,
}

impl BlockEditorModel {
    /// Parse Markdown into a model.
    pub fn from_markdown(
        source: &str,
        extensions: MarkdownExtensions,
    ) -> Result<Self, SharedString> {
        let extensions = super::import::preserve_source_extensions(extensions);
        let doc = parse_document(source, Arc::new(extensions))?;
        let selection = BlockSelection::caret(doc.first_caret());
        Ok(Self {
            doc,
            owner: NEXT_EDITOR_OWNER.fetch_add(1, Ordering::Relaxed),
            selection_epoch: 0,
            source_cache: RefCell::default(),
            prefix_cache: RefCell::default(),
            selection,
            stored_marks: None,
            history: BlockUndoManager::default(),
        })
    }

    /// Replace the content. Fresh ids (old positions fail with
    /// `UnknownBlock`), history cleared.
    pub fn set_source(&mut self, source: &str) -> Result<(), SharedString> {
        let revision = self.doc.revision;
        self.doc = parse_document(source, self.doc.extensions.clone())?;
        self.doc.revision = revision + 1;
        self.selection = BlockSelection::caret(self.doc.first_caret());
        self.stored_marks = None;
        self.history.clear();
        Ok(())
    }

    /// The document as Markdown. Unedited blocks keep the exact bytes they
    /// were loaded from; only blocks an edit touched go through the writer.
    pub fn source(&self) -> String {
        self.source_snapshot().text().to_string()
    }

    /// The caret position at a byte offset into [`Self::source`].
    ///
    /// Offsets inside a block's Markdown markers map to the nearest native
    /// position. Hosts that keep a flat source buffer use this to translate
    /// edits into block positions.
    pub fn position_at_source_offset(&self, offset: usize) -> Option<BlockPosition> {
        let (source, layout) = super::serialize::serialize_with_layout(&self.doc);
        if layout.is_empty() {
            return Some(self.doc.first_caret());
        }
        let offset = offset.min(source.len());
        let offset = (0..=offset)
            .rev()
            .find(|offset| source.is_char_boundary(*offset))
            .unwrap_or(0);
        let (top, top_range) = layout
            .iter()
            .find(|(_, range)| offset <= range.end)
            .or_else(|| layout.last())?;
        let local = offset.saturating_sub(top_range.start);
        let text = source.get(top_range.clone())?;
        let leaves = super::serialize::leaf_layout(&self.doc, *top, text);
        let Some((leaf, leaf_range)) = leaves
            .iter()
            .find(|(_, range)| local < range.end)
            .or_else(|| leaves.last())
        else {
            // The block has no locatable leaf at this offset (frontmatter is
            // a code block whose serialized form does not text-match). A
            // top-level leaf block maps onto itself; anything else falls back
            // to the first leaf at the block's start and the last past it.
            let content = self.doc.get(*top).map(|entry| &entry.content);
            let leaf = match content {
                Some(super::document::BlockContent::Plain(_))
                | Some(super::document::BlockContent::Inline(_))
                | Some(super::document::BlockContent::Atom(_)) => *top,
                _ => if local == 0 {
                    self.doc.leaves().first()
                } else {
                    self.doc.leaves().last()
                }
                .copied()?,
            };
            let max = self.doc.leaf_len(leaf).unwrap_or(0);
            let offset = match content {
                Some(super::document::BlockContent::Atom(_)) => usize::from(local > 0),
                _ => local.min(max),
            };
            return Some(BlockPosition::new(leaf, offset));
        };
        let inside = local.saturating_sub(leaf_range.start);
        let position = match self.doc.get(*leaf).map(|entry| &entry.content) {
            Some(super::document::BlockContent::Inline(inline)) => {
                let repr = text.get(leaf_range.clone()).unwrap_or_default();
                let native = super::serialize::native_offset_for_inline(inline, repr, inside);
                BlockPosition::new(*leaf, native)
            }
            Some(super::document::BlockContent::Plain(code)) => {
                let repr = text.get(leaf_range.clone()).unwrap_or_default();
                let body_start = repr.find('\n').map_or(0, |ix| ix + 1);
                let body_end = repr.rfind('\n').unwrap_or(repr.len());
                let native = inside
                    .saturating_sub(body_start)
                    .min(body_end.saturating_sub(body_start))
                    .min(code.len());
                BlockPosition::new(*leaf, native)
            }
            Some(super::document::BlockContent::Atom(_)) => {
                BlockPosition::new(*leaf, usize::from(inside > 0))
            }
            _ => return Some(self.doc.first_caret()),
        };
        Some(self.doc.clamp(position))
    }

    /// The top-level blocks as `(block, source range)` pairs, in document
    /// order, so a host working in flat source offsets can tell which block a
    /// position belongs to.
    pub fn source_layout(&self) -> Vec<(BlockId, std::ops::Range<usize>)> {
        super::serialize::serialize_with_layout(&self.doc).1
    }

    /// Every caret-bearing leaf as `(block, source range)`, in document
    /// order, so a host can clamp a motion to the leaf it started in (a table
    /// cell, a list item) instead of the whole top-level block.
    pub fn source_leaf_layout(&self) -> Vec<(BlockId, std::ops::Range<usize>)> {
        let (source, layout) = super::serialize::serialize_with_layout(&self.doc);
        let mut out = Vec::new();
        for (top, top_range) in &layout {
            let Some(text) = source.get(top_range.clone()) else {
                continue;
            };
            for (leaf, leaf_range) in super::serialize::leaf_layout(&self.doc, *top, text) {
                out.push((
                    leaf,
                    top_range.start + leaf_range.start..top_range.start + leaf_range.end,
                ));
            }
        }
        out
    }

    /// Source ranges of top-level blocks that have no caret positions inside
    /// them (frontmatter, horizontal rules, custom blocks), so a host working
    /// in flat source offsets can step over them as one unit.
    pub fn opaque_source_ranges(&self) -> Vec<std::ops::Range<usize>> {
        let (_, layout) = super::serialize::serialize_with_layout(&self.doc);
        layout
            .into_iter()
            .filter(|(top, _)| {
                self.doc
                    .get(*top)
                    .map(|entry| &entry.content)
                    .is_some_and(|content| {
                        matches!(content, super::document::BlockContent::Atom(_))
                    })
            })
            .map(|(_, range)| range)
            .collect()
    }

    /// The byte offset into [`Self::source`] that holds `position`.
    ///
    /// The inverse of [`Self::position_at_source_offset`], for hosts that keep
    /// a flat source buffer (a vim adapter, say) and need to read a block
    /// position back as an offset.
    pub fn source_offset_at_position(&self, position: BlockPosition) -> Option<usize> {
        // `position_at_source_offset` is monotonic in the offset, so the
        // inverse is a binary search for the largest offset whose position
        // does not pass `position`. This also covers leaves the text layout
        // cannot locate (frontmatter and other atoms), which snap to the
        // atom's start or end.
        let len = self.source().len();
        let mut lo = 0;
        let mut hi = len;
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let at_or_before = match self.position_at_source_offset(mid) {
                Some(pos) => self
                    .doc
                    .cmp_positions(pos, position)
                    .is_ok_and(|ord| ord != std::cmp::Ordering::Greater),
                None => true,
            };
            if at_or_before {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        Some(lo)
    }

    /// Replace a byte range of [`Self::source`] with plain Markdown text.
    ///
    /// The range and the insert use source offsets, so a host with a flat
    /// buffer (a vim adapter, say) does not need to know block ids. The edit is
    /// one undoable transaction and leaves the caret after the inserted text.
    pub fn replace_source_range(
        &mut self,
        range: std::ops::Range<usize>,
        text: &str,
    ) -> Result<(), super::SourceEditError> {
        if range.start > range.end {
            return Err(super::SourceEditError::InvalidRange);
        }
        let start = self
            .position_at_source_offset(range.start)
            .ok_or(super::SourceEditError::InvalidRange)?;
        let end = self
            .position_at_source_offset(range.end)
            .ok_or(super::SourceEditError::InvalidRange)?;
        let (anchor, head) = if self
            .doc
            .cmp_positions(start, end)
            .is_ok_and(std::cmp::Ordering::is_le)
        {
            (start, end)
        } else {
            (end, start)
        };
        let selection = BlockSelection::Text { anchor, head };
        self.doc
            .validate_selection(&selection)
            .map_err(super::SourceEditError::Selection)?;
        let before = self.selection.clone();
        self.selection = selection;
        if let Err(error) = self.insert_text(text, EditOrigin::Api) {
            self.selection = before;
            return Err(super::SourceEditError::Edit(error));
        }
        Ok(())
    }

    /// Replace a byte range in one inline leaf with `insert`, as one
    /// undoable transaction, and leave the caret at `caret`.
    ///
    /// Used by the wiki-link rules: the range is what the writer typed, and
    /// `insert` is the atom it becomes, or the written source an atom expands
    /// back to.
    pub(crate) fn replace_inline(
        &mut self,
        block: BlockId,
        range: Range<usize>,
        insert: InlineText,
        caret: BlockPosition,
        origin: EditOrigin,
    ) -> Result<(), CommandError> {
        self.transact(origin, |tx| {
            tx.replace_text(block, range, insert)?;
            Ok(Some(BlockSelection::caret(caret)))
        })?;
        Ok(())
    }

    /// Turn an embed block back into the text it was written as.
    pub(crate) fn expand_block(&mut self, block: BlockId) -> bool {
        let Some(entry) = self.doc.get(block) else {
            return false;
        };
        let super::document::BlockContent::Atom(super::document::AtomData::Custom(node)) =
            &entry.content
        else {
            return false;
        };
        let text = if node.as_markdown().is_empty() {
            node.as_text().to_string()
        } else {
            node.as_markdown().to_string()
        };
        self.replace_block_with_text(block, &text)
    }

    /// Replace one block with a custom atom block, as one transaction.
    pub(crate) fn replace_with_block_atom(&mut self, block: BlockId, node: MarkdownNode) -> bool {
        self.transact(EditOrigin::InputRule("embed"), |tx| {
            let (parent, index) = tx
                .doc
                .index_in_parent(block)
                .ok_or(CommandError::Internal("the block left the document".into()))?;
            let atom = DetachedBlock::leaf(
                super::kind::BlockKindData::Custom,
                BlockContent::Atom(AtomData::Custom(node)),
            );
            tx.insert(parent, index, vec![atom])?;
            tx.remove_block(block)?;
            Ok(None)
        })
        .is_ok()
    }

    /// Replace one block with a paragraph holding `text`, as one transaction.
    fn replace_block_with_text(&mut self, block: BlockId, text: &str) -> bool {
        self.transact(EditOrigin::Api, |tx| {
            let (parent, index) = tx
                .doc
                .index_in_parent(block)
                .ok_or(CommandError::Internal("the block left the document".into()))?;
            let paragraph = DetachedBlock::paragraph(InlineText::plain(text, TextMark::default()));
            let id = paragraph.id;
            tx.insert(parent, index, vec![paragraph])?;
            tx.remove_block(block)?;
            Ok(Some(BlockSelection::caret(BlockPosition::new(
                id,
                text.len(),
            ))))
        })
        .is_ok()
    }

    /// Document revision; bumped by every committed transaction.
    pub fn revision(&self) -> u64 {
        self.doc.revision
    }

    /// Read-only view of the block tree.
    pub fn document(&self) -> DocumentRef<'_> {
        DocumentRef { doc: &self.doc }
    }

    /// The current selection.
    pub fn selection(&self) -> &BlockSelection {
        &self.selection
    }

    /// Set the selection after validating it against the document.
    pub fn set_selection(&mut self, selection: BlockSelection) -> Result<(), SelectionError> {
        self.doc.validate_selection(&selection)?;
        if selection != self.selection {
            self.selection_epoch += 1;
            self.stored_marks = None;
            self.history.break_coalescing();
        }
        self.selection = selection;
        Ok(())
    }

    /// Delete `anchor..head` in one leaf (D21 word / line deletes) without
    /// an undo boundary, so a run of word deletes coalesces like Backspace.
    pub(crate) fn delete_span(
        &mut self,
        anchor: BlockPosition,
        head: BlockPosition,
        forward: bool,
    ) -> Result<(), super::command::CommandError> {
        let selection = BlockSelection::Text { anchor, head };
        self.doc
            .validate_selection(&selection)
            .map_err(super::command::CommandError::Selection)?;
        self.selection_epoch += 1;
        self.stored_marks = None;
        self.selection = selection;
        self.delete_as(forward, true)
    }

    /// The caret (head of a text selection); `None` for a block selection.
    pub fn caret(&self) -> Option<BlockPosition> {
        match &self.selection {
            BlockSelection::Text { head, .. } => Some(*head),
            BlockSelection::Blocks { .. } | BlockSelection::Cells { .. } => None,
        }
    }

    /// Marks the next typed text gets (stored marks, else inherited at the caret).
    pub fn active_marks(&self) -> MarkSet {
        if let Some(stored) = &self.stored_marks {
            return MarkSet(stored.clone());
        }
        let Some(caret) = self.caret() else {
            return MarkSet::default();
        };
        MarkSet(self.inherited_marks(caret))
    }

    /// Whether `kind` is on, off or mixed over the selection.
    pub fn mark_state(&self, kind: MarkKind) -> MarkState {
        let Ok(range) = self.doc.resolve_selection(&self.selection) else {
            return MarkState::Off;
        };
        if range.is_collapsed() {
            return if self.active_marks().has(kind) {
                MarkState::On
            } else {
                MarkState::Off
            };
        }
        let (mut on, mut off) = (false, false);
        for (block, lo, hi) in self.text_ranges(range) {
            if let Some(inline) = self.doc.inline(block) {
                for (piece, marks, _) in inline.pieces() {
                    if piece.start < hi && piece.end > lo {
                        if kind.is_set(marks) {
                            on = true
                        } else {
                            off = true
                        }
                    }
                }
            }
        }
        match (on, off) {
            (true, false) => MarkState::On,
            (true, true) => MarkState::Mixed,
            _ => MarkState::Off,
        }
    }

    /// Kind of the text block holding the caret, if any.
    pub fn block_kind_at_caret(&self) -> Option<BlockKind> {
        let caret = self.caret()?;
        self.doc.kind(caret.block).map(|kind| kind.public())
    }

    /// End the current typing group, so the next edit is its own undo step.
    pub fn break_coalescing(&mut self) {
        self.history.break_coalescing();
    }

    /// Whether there is something to undo.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Whether there is something to redo.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Undo one group; returns whether anything changed.
    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.history.pop_undo() else {
            return false;
        };
        if Transaction::replay(&entry.inverse, &mut self.doc).is_err() {
            return false;
        }
        self.selection = self.valid_or_start(entry.selection_before.clone());
        self.stored_marks = None;
        self.history.push_redo(entry);
        if !self.history.can_undo() {
            // Every edit is undone: the tree is back at the loaded source.
            self.doc.origin_clean = true;
        }
        true
    }

    /// Redo one group; returns whether anything changed.
    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.history.pop_redo() else {
            return false;
        };
        self.doc.origin_clean = false;
        if Transaction::replay(&entry.steps, &mut self.doc).is_err() {
            return false;
        }
        self.selection = self.valid_or_start(entry.selection_after.clone());
        self.stored_marks = None;
        self.history.push_undo(entry);
        true
    }

    fn valid_or_start(&self, selection: BlockSelection) -> BlockSelection {
        match self.doc.validate_selection(&selection) {
            Ok(()) => selection,
            Err(_) => match selection {
                BlockSelection::Text { head, .. } => BlockSelection::caret(self.doc.clamp(head)),
                BlockSelection::Cells { head, .. } if self.doc.get(head).is_some() => {
                    BlockSelection::caret(BlockPosition::new(head, 0))
                }
                BlockSelection::Blocks { .. } | BlockSelection::Cells { .. } => {
                    BlockSelection::caret(self.doc.first_caret())
                }
            },
        }
    }

    /// Run `build` as one transaction: normalize, commit, record history.
    /// `build` returns the caret to leave behind. On error nothing changes.
    pub(crate) fn transact(
        &mut self,
        origin: EditOrigin,
        build: impl FnOnce(&mut TransactionBuilder<'_>) -> Result<Option<BlockSelection>, CommandError>,
    ) -> Result<bool, CommandError> {
        let before = self.selection.clone();
        let mut tx = TransactionBuilder::new(&mut self.doc);
        let after = match build(&mut tx) {
            Ok(after) => after,
            Err(err) => {
                tx.rollback();
                return Err(err);
            }
        };
        let tx = tx
            .finish(origin, before.clone(), before.clone())
            .map_err(CommandError::from)?;
        let changed = !tx.is_empty();
        // Without an explicit caret, map the old selection through the steps.
        let after = after
            .or_else(|| tx.map_selection(&before))
            .unwrap_or(before);
        let after = self.valid_or_start(after);
        let mut tx = tx;
        tx.selection_after = after.clone();
        self.selection = after;
        self.history.record(tx);
        Ok(changed)
    }

    #[cfg(test)]
    pub(crate) fn doc(&self) -> &EditorDocument {
        &self.doc
    }
}
