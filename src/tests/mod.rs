mod atoms;
mod commands;
mod host;
mod projection;
mod props;
mod repro;
mod round_trip;
mod source_exact;
mod undo;
mod view;

use super::*;
use gpui_kit::base::text::MarkdownExtensions;

pub(super) fn model(source: &str) -> BlockEditorModel {
    BlockEditorModel::from_markdown(source, MarkdownExtensions::default()).unwrap()
}

/// A model parsed with explicit import options.
pub(super) fn model_options(
    source: &str,
    extensions: MarkdownExtensions,
    fidelity: SourceFidelity,
    scanner: Option<InlineAtomScanner>,
) -> BlockEditorModel {
    BlockEditorModel::from_markdown_with(
        source,
        crate::import::ImportOptions {
            extensions: std::sync::Arc::new(crate::import::preserve_source_extensions(extensions)),
            fidelity,
            inline_atoms: scanner,
        },
    )
    .unwrap()
}

/// A model that keeps the bytes of blocks an edit never touched.
pub(super) fn preserving(source: &str) -> BlockEditorModel {
    model_options(
        source,
        MarkdownExtensions::default(),
        SourceFidelity::PreserveUnedited,
        None,
    )
}

/// The typed data a mention atom carries.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Mention {
    pub(super) handle: String,
}

/// A scanner for `@handle` mentions.
pub(super) fn mention_scanner() -> InlineAtomScanner {
    std::sync::Arc::new(|text: &str| {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut ix = 0;
        while ix < bytes.len() {
            if bytes[ix] != b'@' {
                ix += 1;
                continue;
            }
            let start = ix;
            let mut end = ix + 1;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end == start + 1 {
                ix += 1;
                continue;
            }
            let handle = text[start + 1..end].to_owned();
            out.push(
                InlineAtomSpan::new(start..end, "mention", Mention { handle })
                    .text(&text[start..end])
                    .markdown(&text[start..end]),
            );
            ix = end;
        }
        out
    })
}

/// Caret at `offset` in the `ix`-th caret leaf.
pub(super) fn caret_in(model: &mut BlockEditorModel, ix: usize, offset: usize) -> BlockPosition {
    let id = model.document().leaves().nth(ix).unwrap().id();
    let pos = BlockPosition::new(id, offset);
    model.set_selection(BlockSelection::caret(pos)).unwrap();
    pos
}

/// Caret at the end of the `ix`-th caret leaf.
pub(super) fn caret_at_end(model: &mut BlockEditorModel, ix: usize) -> BlockPosition {
    let leaf = model.document().leaves().nth(ix).unwrap();
    let len = leaf.text().map(str::len).unwrap_or(1);
    let id = leaf.id();
    let pos = BlockPosition::new(id, len);
    model.set_selection(BlockSelection::caret(pos)).unwrap();
    pos
}

pub(super) fn select(model: &mut BlockEditorModel, ix: usize, range: std::ops::Range<usize>) {
    let id = model.document().leaves().nth(ix).unwrap().id();
    model
        .set_selection(BlockSelection::Text {
            anchor: BlockPosition::new(id, range.start),
            head: BlockPosition::new(id, range.end),
        })
        .unwrap();
}

pub(super) fn assert_invariants(model: &BlockEditorModel) {
    model.doc().check_invariants().unwrap();
}
