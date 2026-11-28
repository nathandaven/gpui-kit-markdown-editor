//! Inline and block embeds: `![[target]]` and `![[target|display]]`.
//!
//! The Markdown parser leaves the brackets as literal text. The editor turns
//! each embed into one inline atom, so the host can draw the target in place,
//! and keeps the written form in the atom so a save puts it back.

use gpui_kit::base::text::MarkdownNode;

/// The plugin name an inline embed atom renders under.
pub const EMBED_NAME: &str = "markdown-editor-embed";

/// The plugin name a block embed renders under: an embed alone on its line.
pub const EMBED_BLOCK_NAME: &str = "markdown-editor-embed-block";

/// The written pieces of one embed, carried by its inline atom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Embed {
    /// the target the embed names, heading or block anchor included.
    pub target: String,
    /// the text a link would show, defaulting to the target.
    pub display: String,
}

/// One `![[target]]` or `![[target|display]]` in a text run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) target: String,
    pub(crate) display: String,
}

impl Span {
    /// The atom for this embed, over `written`, the source it came from.
    pub(crate) fn node(&self, written: &str) -> MarkdownNode {
        self.markdown_node(EMBED_NAME, written)
    }

    fn markdown_node(&self, name: &str, written: &str) -> MarkdownNode {
        MarkdownNode::new(
            name,
            Embed {
                target: self.target.clone(),
                display: self.display.clone(),
            },
        )
        .text(self.display.clone())
        .markdown(written)
    }
}

/// Every embed written in `text`, in order.
pub(crate) fn spans(text: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut index = 0;
    while let Some(open) = text.get(index..).and_then(|rest| rest.find("![[")) {
        let start = index + open;
        let Some(close) = text.get(start + 3..).and_then(|rest| rest.find("]]")) else {
            break;
        };
        let end = start + 3 + close + 2;
        let inner = &text[start + 3..start + 3 + close];
        index = end;
        if inner.is_empty() || inner.contains(['[', '\n', '\r']) {
            continue;
        }
        let (target, display) = match inner.split_once('|') {
            Some((target, display)) => (target, display),
            None => (inner, inner),
        };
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
