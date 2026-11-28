//! Host-defined inline atoms.
//!
//! The Markdown parser leaves a host's own inline syntax as literal text. A
//! host that wants that text to render and edit as one object registers an
//! [`InlineAtomScanner`]: the importer runs it over every text run and turns
//! each span it returns into an inline atom. The editor does not need to know
//! the syntax.

use std::{any::Any, ops::Range, sync::Arc};

use gpui::SharedString;
use gpui_kit::base::text::MarkdownNode;

/// One atom a host scanner found in a text run.
///
/// `range` is the atom's byte range in the run. `node` is what the editor and
/// the host's renderer see: a stable plugin name, typed data, the displayed
/// text, and the Markdown the atom writes back.
#[derive(Clone, Debug)]
pub struct InlineAtomSpan {
    range: Range<usize>,
    node: MarkdownNode,
}

impl InlineAtomSpan {
    /// An atom over `range`, rendered under the stable plugin `name`, with
    /// `data` as its typed payload.
    ///
    /// The written Markdown defaults to the displayed text. Call
    /// [`Self::markdown`] when the two differ.
    pub fn new(
        range: Range<usize>,
        name: impl Into<SharedString>,
        data: impl Any + Send + Sync + 'static,
    ) -> Self {
        Self {
            range,
            node: MarkdownNode::new(name, data),
        }
    }

    /// The text the editor shows for this atom, and its accessibility name.
    pub fn text(mut self, text: impl Into<SharedString>) -> Self {
        self.node = self.node.text(text);
        self
    }

    /// The Markdown a save writes for this atom, brackets and all.
    pub fn markdown(mut self, markdown: impl Into<SharedString>) -> Self {
        self.node = self.node.markdown(markdown);
        self
    }

    /// The atom's byte range in the text run that was scanned.
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// The node the editor renders and writes.
    pub fn node(&self) -> &MarkdownNode {
        &self.node
    }

    /// Take the node, leaving the range behind.
    pub fn into_node(self) -> MarkdownNode {
        self.node
    }
}

/// Maps a text run to the atoms it holds, in order.
///
/// The scanner sees the leaf's text after parsing and marking, so it decides
/// what the syntax is. Returned spans must be sorted, non-overlapping, on
/// character boundaries, and inside the run. The importer skips anything that
/// is not, so a broken scanner leaves the text alone instead of panicking.
pub type InlineAtomScanner = Arc<dyn Fn(&str) -> Vec<InlineAtomSpan> + Send + Sync + 'static>;

/// The scanner's spans that the importer can use, in order.
pub(crate) fn valid_spans(scanner: &InlineAtomScanner, text: &str) -> Vec<InlineAtomSpan> {
    let mut spans = scanner(text);
    spans.sort_by_key(|span| span.range.start);
    let mut out: Vec<InlineAtomSpan> = Vec::new();
    for span in spans {
        let range = span.range.clone();
        let valid = range.start < range.end
            && range.end <= text.len()
            && text.is_char_boundary(range.start)
            && text.is_char_boundary(range.end)
            && out.last().is_none_or(|held| held.range.end <= range.start);
        if valid {
            out.push(span);
        }
    }
    out
}
