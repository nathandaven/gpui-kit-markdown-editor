//! `markdown::parse` output (`BlockNode`) into the editor model.

use std::{collections::HashMap, ops::Range, sync::Arc};

use gpui::SharedString;

use super::{
    document::{AtomData, BlockContent, EditorDocument},
    embed,
    inline::{InlineAtom, InlineText},
    kind::BlockKindData,
    link,
    step::DetachedBlock,
    transaction::TransactionBuilder,
    wiki,
};
use gpui_kit::base::text::{
    MarkdownExtensions, MarkdownNode,
    editor_host::{BlockNode, InlineNode, LinkMark, Paragraph, TextMark, parse_markdown},
};

pub(crate) fn parse_document(
    source: &str,
    extensions: Arc<MarkdownExtensions>,
) -> Result<EditorDocument, SharedString> {
    let parsed = parse_markdown(source, extensions.clone())?;
    let mut doc = EditorDocument::empty(extensions);
    let root = doc.root;
    // Drop the placeholder paragraph of the empty document.
    doc.detach(root, 0);
    let mut defs = Defs::new();
    collect_definitions(&parsed, &mut defs);
    let mut blocks = Vec::new();
    for node in parsed.iter() {
        import_block(node, &defs, &mut blocks);
    }
    for (ix, block) in blocks.into_iter().enumerate() {
        doc.attach(root, ix, block);
    }
    // Same structural rules as after every transaction (empty list items
    // get a paragraph, an empty document gets one leaf). The steps of this
    // pass are not history.
    let mut tx = TransactionBuilder::new(&mut doc);
    tx.normalize()
        .map_err(|e| SharedString::from(format!("{e:?}")))?;
    drop(tx);
    doc.structure_dirty = true;
    doc.refresh_order();
    // Markdown parsers omit final blank paragraphs. Reconstruct that editable
    // boundary as real document nodes, never a mutable raw-source shadow.
    // Primary AST spans distinguish exterior footer trivia from line endings
    // owned by an unterminated code fence/body.
    let exterior_start = parsed
        .last()
        .and_then(BlockNode::span)
        .map_or(0, |span| span.end);
    let exterior = source.get(exterior_start..).unwrap_or_default();
    let trimmed_spaces = exterior.trim_end_matches([' ', '\t']);
    let stripped = trimmed_spaces.trim_end_matches(['\r', '\n']);
    let line_ends = &trimmed_spaces[stripped.len()..];
    let ending_count = if line_ends.contains('\n') {
        line_ends.bytes().filter(|b| *b == b'\n').count()
    } else {
        line_ends.len()
    };
    for _ in 0..ending_count.div_ceil(2) {
        let index = doc.children(root).len();
        doc.attach(
            root,
            index,
            DetachedBlock::leaf(
                BlockKindData::Paragraph,
                BlockContent::Inline(InlineText::default()),
            ),
        );
    }
    doc.refresh_order();

    // CommonMark ignores terminal paragraph spaces, but in a live editing
    // buffer they separate the next typed/dictated word. Restore that trivia
    // into the document, not a second mutable source buffer. Code retains its
    // exact own body and must not inherit trivia after its closing fence.
    let trimmed = source.trim_end_matches([' ', '\t']);
    let mut tail = &source[trimmed.len()..];
    let last = *doc.leaves().last().unwrap();
    if (matches!(doc.kind(last), Some(BlockKindData::Heading { .. }))
        || doc.index_in_parent(last).is_some_and(|(parent, _)| {
            matches!(doc.kind(parent), Some(BlockKindData::ListItem { .. }))
        }))
        && doc.inline(last).is_some_and(|inline| inline.is_empty())
    {
        // One space is the empty heading's structural marker separator.
        tail = tail.strip_prefix(' ').unwrap_or(tail);
    }
    if !tail.is_empty()
        && let Some(entry) = doc.get_mut(last)
        && let BlockContent::Inline(inline) = &mut entry.content
    {
        inline.push(InlineText::plain(tail, TextMark::default()));
    }
    doc.revision = 0;
    // Importing is not an edit: every parsed block still matches the source
    // it came from, and normalization must not mark blocks dirty.
    doc.block_revisions.clear();
    let mut previous_end = 0;
    let top: Vec<_> = doc.children(root).to_vec();
    for id in top {
        let Some(span) = doc.get(id).and_then(|entry| entry.span.clone()) else {
            continue;
        };
        if span.start < previous_end || span.end > source.len() {
            continue;
        }
        doc.origin_order
            .push((id, previous_end..span.start, span.clone()));
        previous_end = span.end;
    }
    doc.origin_tail = Some(source.get(previous_end..).unwrap_or_default().to_owned());
    doc.origin = Some(source.to_owned());
    Ok(doc)
}

fn leaf(kind: BlockKindData, content: BlockContent) -> DetachedBlock {
    DetachedBlock::leaf(kind, content)
}

fn import_children(nodes: &[BlockNode], defs: &Defs) -> Vec<DetachedBlock> {
    let mut out = Vec::new();
    for node in nodes {
        import_block(node, defs, &mut out);
    }
    out
}

pub(crate) fn import_block(node: &BlockNode, defs: &Defs, out: &mut Vec<DetachedBlock>) {
    let mut block = match node {
        // An HTML container: splice its children in place.
        BlockNode::Root { children, .. } => {
            for child in children {
                import_block(child, defs, out);
            }
            return;
        }
        BlockNode::Paragraph(paragraph) => {
            let inline = import_inline(paragraph, defs);
            if let Some(node) = lone_embed(&inline) {
                leaf(
                    BlockKindData::Custom,
                    BlockContent::Atom(AtomData::Custom(node)),
                )
            } else {
                leaf(BlockKindData::Paragraph, BlockContent::Inline(inline))
            }
        }
        BlockNode::Heading {
            level, children, ..
        } => leaf(
            BlockKindData::Heading { level: *level },
            BlockContent::Inline(import_inline(children, defs)),
        ),
        BlockNode::Blockquote { children, .. } => {
            DetachedBlock::container(BlockKindData::Blockquote, import_children(children, defs))
        }
        BlockNode::List {
            children,
            ordered,
            start,
            ..
        } => DetachedBlock::container(
            BlockKindData::List {
                ordered: *ordered,
                start: *start,
            },
            import_children(children, defs),
        ),
        BlockNode::ListItem {
            children,
            spread,
            checked,
            ..
        } => {
            let mut children = import_children(children, defs);
            // A parsed bare marker is an editable empty item, not an empty
            // container to prune during normalization.
            if children.is_empty() {
                children.push(DetachedBlock::paragraph(InlineText::new()));
            }
            DetachedBlock::container(
                BlockKindData::ListItem {
                    checked: *checked,
                    spread: *spread,
                },
                children,
            )
        }
        BlockNode::CodeBlock(code) => {
            let text = code.code().to_string();
            leaf(
                BlockKindData::CodeBlock {
                    lang: code.lang(),
                    meta: code.meta(),
                },
                BlockContent::Plain(text),
            )
        }
        BlockNode::Custom { node, .. } => leaf(
            BlockKindData::Custom,
            BlockContent::Atom(AtomData::Custom(node.clone())),
        ),
        BlockNode::Table(table) => {
            let rows = table
                .rows()
                .map(|row| {
                    DetachedBlock::container(
                        BlockKindData::TableRow,
                        row.map(|cell| {
                            leaf(
                                BlockKindData::TableCell,
                                BlockContent::Inline(import_inline(cell, defs)),
                            )
                        })
                        .collect(),
                    )
                })
                .collect();
            DetachedBlock::container(
                BlockKindData::Table {
                    aligns: table.column_aligns().to_vec(),
                },
                rows,
            )
        }
        BlockNode::Break { html, .. } => leaf(
            BlockKindData::Break { html: *html },
            BlockContent::Atom(AtomData::None),
        ),
        BlockNode::HorizontalRule { .. } => leaf(
            BlockKindData::HorizontalRule,
            BlockContent::Atom(AtomData::None),
        ),
        BlockNode::Definition {
            identifier,
            url,
            title,
            ..
        } => leaf(
            BlockKindData::Definition {
                identifier: identifier.clone(),
                url: url.clone(),
                title: title.clone(),
            },
            BlockContent::Atom(AtomData::None),
        ),
        BlockNode::Unknown | _ => leaf(BlockKindData::Unknown, BlockContent::Atom(AtomData::None)),
    };
    block.span = node.span().map(|span| span.start..span.end);
    out.push(block);
}

/// Convert a paragraph's inline nodes into normalized runs. `InlineNode.marks`
/// may overlap (`**b*c*d**` gives bold 0..3 and italic 1..2), so split at
/// every boundary and merge the marks covering each piece.
///
/// Reference links (`[text][id]`) arrive with an empty url and an
/// identifier; they are resolved against the document's definitions so the
/// canonical output is an inline link. Unresolved references (and footnote
/// links) lose their link mark: documented lossiness.
pub(crate) fn import_inline(paragraph: &Paragraph, defs: &Defs) -> InlineText {
    let mut out = InlineText::new();
    for node in paragraph.children() {
        out.push(import_inline_node(node));
    }
    let len = out.len();
    out.map_marks(0..len, |mark| match &mark.link {
        Some(link) if link.url.is_empty() => {
            let link = link
                .identifier
                .as_ref()
                .and_then(|id| defs.get(&SharedString::from(id.to_lowercase())))
                .map(|(url, title)| LinkMark {
                    url: url.clone(),
                    identifier: None,
                    title: title.clone(),
                });
            TextMark {
                link,
                ..mark.clone()
            }
        }
        _ => mark.clone(),
    });
    link_atoms(out)
}

/// Replace runs of one Markdown link with one inline atom, so the host can
/// draw its tooltip and external-link mark.
fn link_atoms(inline: InlineText) -> InlineText {
    let pieces: Vec<_> = inline
        .pieces()
        .map(|(range, marks, atom)| (range, marks.clone(), atom.cloned()))
        .collect();
    let text = inline.text();
    let mut out = InlineText::new();
    let mut ix = 0;
    while ix < pieces.len() {
        let (range, marks, atom) = &pieces[ix];
        // A title keeps the link as a run: the atom has no place for it yet.
        let link = marks
            .link
            .as_ref()
            .filter(|link| link.title.is_none() && atom.is_none());
        let Some(link) = link else {
            match atom {
                Some(atom) => out.push(InlineText::atom(atom.clone(), marks.clone())),
                None => out.push(InlineText::plain(&text[range.clone()], marks.clone())),
            }
            ix += 1;
            continue;
        };
        let url = link.url.clone();
        let mut plain = marks.clone();
        plain.link = None;
        let mut end = range.end;
        let mut end_ix = ix + 1;
        while end_ix < pieces.len() {
            let (range, marks, atom) = &pieces[end_ix];
            let same =
                atom.is_none() && marks.link.as_ref().is_some_and(|other| other.url == url) && {
                    let mut other = marks.clone();
                    other.link = None;
                    other == plain
                };
            if !same {
                break;
            }
            end = range.end;
            end_ix += 1;
        }
        let label = &text[range.start..end];
        out.push(InlineText::atom(
            InlineAtom::Custom(link::node(&url, label)),
            plain,
        ));
        ix = end_ix;
    }
    out
}

pub(crate) type Defs = HashMap<SharedString, (SharedString, Option<SharedString>)>;

pub(crate) fn collect_definitions(nodes: &[BlockNode], defs: &mut Defs) {
    for node in nodes {
        match node {
            BlockNode::Definition {
                identifier,
                url,
                title,
                ..
            } => {
                defs.insert(
                    identifier.to_lowercase().into(),
                    (url.clone(), title.clone()),
                );
            }
            BlockNode::Root { children, .. }
            | BlockNode::Blockquote { children, .. }
            | BlockNode::List { children, .. }
            | BlockNode::ListItem { children, .. } => collect_definitions(children, defs),
            _ => {}
        }
    }
}

fn import_inline_node(node: &InlineNode) -> InlineText {
    let merged_marks = || {
        let mut mark = TextMark::default();
        for (_, layer) in node.mark_runs() {
            mark.merge(layer.clone());
        }
        mark
    };
    if let Some(custom) = node.as_custom() {
        return InlineText::atom(InlineAtom::Custom(custom.clone()), merged_marks());
    }
    if let Some(image) = node.as_image() {
        return InlineText::atom(InlineAtom::Image(image.clone()), merged_marks());
    }
    let text: &str = node.text();
    let mut out = InlineText::new();
    let mut cursor = 0;
    // An embed is `![[...]]`, so its span owns the `[[...]]` inside it. Walk
    // the embeds first and run the wiki scan only between them.
    for span in embed::spans(text) {
        push_wikilinks(&mut out, node, text, cursor..span.start);
        let written = &text[span.start..span.end];
        out.push(InlineText::atom(
            InlineAtom::Custom(span.node(written)),
            covering_mark(node, span.start, span.end),
        ));
        cursor = span.end;
    }
    push_wikilinks(&mut out, node, text, cursor..text.len());
    out
}

/// The embed atom a paragraph holds when nothing else is on its line, as a
/// block atom the host can draw at full width.
fn lone_embed(inline: &InlineText) -> Option<MarkdownNode> {
    let mut found = None;
    for (range, _, atom) in inline.pieces() {
        if atom.is_none() && inline.text()[range].trim().is_empty() {
            continue;
        }
        if found.is_some() {
            return None;
        }
        let Some(InlineAtom::Custom(node)) = atom else {
            return None;
        };
        if node.name() != embed::EMBED_NAME {
            return None;
        }
        let data = node.data::<embed::Embed>()?;
        found = Some(
            MarkdownNode::new(embed::EMBED_BLOCK_NAME, data.clone())
                .text(node.as_text())
                .markdown(node.as_markdown()),
        );
    }
    found
}

/// Push the wiki links in `text[range]`, and the text around them.
fn push_wikilinks(out: &mut InlineText, node: &InlineNode, text: &str, range: Range<usize>) {
    let slice = text.get(range.clone()).unwrap_or_default();
    let mut cursor = range.start;
    for span in wiki::spans(slice) {
        let start = range.start + span.start;
        let end = range.start + span.end;
        push_plain_range(out, node, text, cursor..start);
        // The atom holds the whole written link, so a save keeps the brackets
        // and the alias exactly as typed. The app registers the renderer.
        out.push(InlineText::atom(
            InlineAtom::Custom(span.node(&text[start..end])),
            covering_mark(node, start, end),
        ));
        cursor = end;
    }
    push_plain_range(out, node, text, cursor..range.end);
}

/// Push `text[range]` as runs split at the node's mark boundaries.
fn push_plain_range(out: &mut InlineText, node: &InlineNode, text: &str, range: Range<usize>) {
    let mut cuts = vec![range.start, range.end];
    for (marks, _) in node.mark_runs() {
        cuts.push(marks.start.clamp(range.start, range.end));
        cuts.push(marks.end.clamp(range.start, range.end));
    }
    cuts.sort_unstable();
    cuts.dedup();
    for pair in cuts.windows(2) {
        let (lo, hi) = (pair[0], pair[1]);
        if lo >= hi || !text.is_char_boundary(lo) || !text.is_char_boundary(hi) {
            continue;
        }
        out.push(InlineText::plain(
            &text[lo..hi],
            covering_mark(node, lo, hi),
        ));
    }
}

/// The marks covering `lo..hi`, merged.
fn covering_mark(node: &InlineNode, lo: usize, hi: usize) -> TextMark {
    let mut mark = TextMark::default();
    for (range, layer) in node.mark_runs() {
        if range.start <= lo && hi <= range.end {
            mark.merge(layer.clone());
        }
    }
    mark
}

/// Footnotes and unsupported HTML are outside the editable block vocabulary. Keep their original
/// source in opaque, selectable atoms rather than accepting the display
/// parser's decorated-prose projection. Uses the same AST/parser pipeline as
/// every other editor node; no second parser or mutable source mirror.
pub(crate) fn preserve_source_extensions(extensions: MarkdownExtensions) -> MarkdownExtensions {
    use ::markdown::mdast::Node;
    use gpui_kit::base::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin};

    struct SourceAtom {
        block: bool,
    }
    impl MarkdownPlugin for SourceAtom {
        fn name(&self) -> &str {
            if self.block {
                "editor-source-block"
            } else {
                "editor-source-inline"
            }
        }
        fn is_block(&self) -> bool {
            self.block
        }
        fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
            let known_html = if let Node::Html(html) = node {
                let lower = html.value.to_ascii_lowercase();
                let tag = lower
                    .trim_start_matches('<')
                    .trim_start_matches('/')
                    .split(|ch: char| !ch.is_ascii_alphabetic())
                    .next()
                    .unwrap_or_default();
                matches!(tag, "u" | "mark" | "em" | "strong" | "s" | "del" | "br")
            } else {
                false
            };
            let accepts = if self.block {
                matches!(node, Node::FootnoteDefinition(_))
                    || (matches!(node, Node::Html(_)) && !known_html)
            } else {
                matches!(node, Node::FootnoteReference(_))
                    || (matches!(node, Node::Html(_)) && !known_html)
            };
            if !accepts {
                return None;
            }
            let source = cx.node_source(node)?;
            // Block spans may include separator line endings. The root owns
            // those boundaries; retaining them here adds a blank line on every
            // export/import cycle. Internal content remains verbatim.
            let source = if self.block {
                source.trim_end_matches(['\r', '\n'])
            } else {
                source
            };
            let source = if self.block {
                // The AST span starts after the first container marker, but
                // later source lines still include it. Strip only matching
                // continuation prefixes, preserving body indentation and lazy
                // lines. The root serializer will add the containers once.
                let start = node.position()?.start.offset;
                let line_start = cx.source()[..start].rfind('\n').map_or(0, |ix| ix + 1);
                let prefix = &cx.source()[line_start..start];
                let continuation = prefix
                    .chars()
                    .map(|ch| if ch == '>' { '>' } else { ' ' })
                    .collect::<String>();
                source
                    .split('\n')
                    .enumerate()
                    .map(|(ix, line)| {
                        if ix == 0 || continuation.is_empty() {
                            line
                        } else if line.trim_end() == continuation.trim_end() {
                            ""
                        } else {
                            line.strip_prefix(&continuation).unwrap_or(line)
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                source.to_owned()
            };
            Some(
                MarkdownNode::new(self.name(), ())
                    .text(source.clone())
                    .markdown(source),
            )
        }
    }
    extensions
        .plugin(SourceAtom { block: true })
        .plugin(SourceAtom { block: false })
}
