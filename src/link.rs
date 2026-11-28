//! Markdown links as inline atoms.
//!
//! A link renders through the host, which draws the text, a tooltip and an
//! external-link mark. The atom keeps the source form, so a save writes the
//! same `[text](url)` or `<url>` back.

use gpui_kit::base::text::MarkdownNode;

/// The plugin name a Markdown link atom renders under.
pub const LINK_NAME: &str = "markdown-editor-link";

/// The written pieces of one Markdown link, carried by its inline atom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// the target the link names.
    pub url: String,
    /// the text the editor shows for the link.
    pub text: String,
}

/// The atom for `url` over `text`.
pub(crate) fn node(url: &str, text: &str) -> MarkdownNode {
    let markdown = if text == url && angle_safe(url) {
        format!("<{url}>")
    } else {
        format!(
            "[{text}]({})",
            super::markdown_source::markdown_destination(url)
        )
    };
    MarkdownNode::new(
        LINK_NAME,
        Link {
            url: url.to_owned(),
            text: text.to_owned(),
        },
    )
    .text(text)
    .markdown(markdown)
}

/// Whether `url` can be written inside `<...>` as an autolink.
pub(crate) fn angle_safe(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once(':') else {
        return false;
    };
    matches!(scheme, "http" | "https" | "mailto" | "ftp") && !rest.is_empty()
}
