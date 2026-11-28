//! Wiki links: `[[target]]` and `[[target|display]]`.
//!
//! The Markdown parser leaves the brackets as literal text. The editor turns
//! each link into one inline atom, so it draws as a link and edits as a unit,
//! and keeps the written form in the atom so a save puts the same brackets
//! back.

use gpui_kit::base::text::MarkdownNode;

/// The plugin name a wiki link atom renders under.
pub const WIKILINK_NAME: &str = "markdown-editor-wikilink";

/// The written pieces of one wiki link, carried by its inline atom.
///
/// `target` is what the link names, and `display` is what the editor shows:
/// the alias after a pipe, or the target when there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wikilink {
    /// the document the link names, as the author wrote it.
    pub target: String,
    /// the text the editor shows for the link.
    pub display: String,
}

/// One `[[target]]` or `[[target|display]]` in a text run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) target: String,
    pub(crate) display: String,
}

impl Span {
    /// The atom for this link, over `written`, the source the link came from.
    pub(crate) fn node(&self, written: &str) -> MarkdownNode {
        MarkdownNode::new(
            WIKILINK_NAME,
            Wikilink {
                target: self.target.clone(),
                display: self.display.clone(),
            },
        )
        .text(self.display.clone())
        .markdown(written)
    }
}

/// Every wiki link written in `text`, in order.
pub(crate) fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut index = 0;
    while let Some(open) = text.get(index..).and_then(|rest| rest.find("[[")) {
        let start = index + open;
        let before = text.get(..start).and_then(|head| head.chars().next_back());
        index = start + 2;
        if matches!(before, Some('!' | '\\')) {
            continue;
        }
        let Some(close) = text.get(start + 2..).and_then(|rest| rest.find("]]")) else {
            break;
        };
        let end = start + 2 + close + 2;
        let inner = &text[start + 2..start + 2 + close];
        index = end;
        if inner.is_empty() || inner.contains(['[', '\n', '\r']) {
            continue;
        }
        let (target, display) = split_alias(inner);
        if target.is_empty() || display.is_empty() {
            continue;
        }
        out.push(Span {
            start,
            end,
            target: target.to_owned(),
            display: display.to_owned(),
        });
    }
    out
}

/// The link ending at `caret`, so an input rule can claim `[[...]]` just typed.
pub(crate) fn span_ending_at(text: &str, caret: usize) -> Option<Span> {
    spans(text).into_iter().rev().find(|span| span.end == caret)
}

/// `[[target|display]]` splits at the first pipe that is not escaped.
fn split_alias(inner: &str) -> (&str, &str) {
    let bytes = inner.as_bytes();
    let mut ix = 0;
    while ix < bytes.len() {
        match bytes[ix] {
            b'\\' => ix += 2,
            b'|' => return (&inner[..ix], &inner[ix + 1..]),
            _ => ix += 1,
        }
    }
    (inner, inner)
}
