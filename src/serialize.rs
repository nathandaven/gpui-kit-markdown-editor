//! `EditorDocument` to canonical Markdown. Blocks are written here; inline
//! content goes through main's `MarkdownSource` with the editor's options
//! (`<mark>`, whitespace hoisting, escaping). Table cells use the same inline
//! path rather than `Paragraph::to_markdown`, which is lossy on main.

use super::{
    document::{AtomData, BlockContent, EditorDocument},
    id::BlockId,
    inline::{InlineAtom, InlineText},
    kind::BlockKindData,
};
use crate::markdown_source::{
    MarkdownSource, MarkdownSourceOptions, markdown_destination, markdown_title,
};
use gpui_kit::base::text::editor_host::ColumnAlign;

pub(crate) fn editor_source_options() -> MarkdownSourceOptions {
    MarkdownSourceOptions {
        highlight_as_html: true,
        hoist_whitespace: true,
        escape_literals: true,
    }
}

pub(crate) fn serialize(doc: &EditorDocument) -> String {
    serialize_with_layout(doc).0
}

/// Serialize the document and return the output byte range of every top-level
/// block. An unedited block is copied from the source it was loaded from, so
/// only blocks an edit touched go through the canonical writer. Gaps between
/// blocks, including blank lines and trailing whitespace, stay verbatim.
pub(crate) fn serialize_with_layout(
    doc: &EditorDocument,
) -> (String, Vec<(BlockId, std::ops::Range<usize>)>) {
    if doc.origin.is_none() {
        return canonical_with_layout(doc);
    }
    let origin = doc.origin.as_deref().unwrap_or_default();
    let current: std::collections::HashSet<BlockId> =
        doc.children(doc.root).iter().copied().collect();
    let mut emitted = std::collections::HashSet::new();
    let mut order = 0;
    let mut previous_generic = false;
    let mut out = String::new();
    let mut layout = Vec::new();
    let top = doc.children(doc.root);
    let last_original = top.iter().rposition(|id| {
        doc.origin_order
            .iter()
            .any(|(original, _, _)| original == id)
    });
    for (index, id) in top.iter().copied().enumerate() {
        let start = out.len();
        let following_nonempty = top[index + 1..]
            .iter()
            .any(|other| !block(doc, *other).is_empty());
        let span = doc.get(id).and_then(|entry| entry.span.clone());
        let edited = !doc.origin_clean && doc.block_revisions.contains_key(&id);
        // Skip original blocks that are removed or already emitted elsewhere
        // (a move), so the next block in original order can match.
        while let Some((original, _, _)) = doc.origin_order.get(order) {
            if current.contains(original) && !emitted.contains(original) {
                break;
            }
            order += 1;
        }
        let original =
            doc.origin_order
                .get(order)
                .cloned()
                .filter(|(original, prefix, original_span)| {
                    *original == id
                        && span.as_ref() == Some(original_span)
                        && prefix.start <= prefix.end
                        && prefix.end == original_span.start
                        && original_span.end <= origin.len()
                        && origin.is_char_boundary(prefix.start)
                        && origin.is_char_boundary(prefix.end)
                        && origin.is_char_boundary(original_span.start)
                        && origin.is_char_boundary(original_span.end)
                });
        match original {
            Some((_, prefix, span)) => {
                if !out.is_empty() {
                    if previous_generic || prefix.start == prefix.end {
                        out.push_str("\n\n");
                    } else {
                        out.push_str(&origin[prefix.start..prefix.end]);
                    }
                }
                if edited {
                    out.push_str(&block(doc, id));
                    // The AST span can own a trailing line ending the
                    // canonical block text does not write.
                    let source = &origin[span.start..span.end];
                    let trimmed = source.trim_end_matches(['\r', '\n']);
                    out.push_str(&source[trimmed.len()..]);
                } else {
                    out.push_str(&origin[span.start..span.end]);
                }
                emitted.insert(id);
                order += 1;
                previous_generic = false;
            }
            None => {
                let text = block(doc, id);
                // A trailing empty admission node is already covered by the
                // source tail; writing both duplicates the line endings.
                if text.is_empty()
                    && !edited
                    && doc
                        .origin_tail
                        .as_ref()
                        .is_some_and(|tail| !tail.is_empty())
                    && last_original.is_some_and(|last| index > last)
                {
                    layout.push((id, start..out.len()));
                    continue;
                }
                if !text.is_empty() {
                    if !out.is_empty() && !out.ends_with("\n\n") {
                        if out.ends_with('\n') {
                            out.push('\n');
                        } else {
                            out.push_str("\n\n");
                        }
                    }
                    out.push_str(&text);
                } else if !out.is_empty() && !out.ends_with("\n\n") {
                    // An empty paragraph between two blocks is two blank
                    // separators. A trailing one is a single separator; source
                    // tail already covering it adds none.
                    if following_nonempty {
                        out.push_str("\n\n\n\n");
                    } else {
                        out.push_str("\n\n");
                    }
                }
                previous_generic = true;
            }
        }
        layout.push((id, start..out.len()));
    }
    if let Some(tail) = &doc.origin_tail {
        out.push_str(tail);
    }
    (out, layout)
}

/// The canonical writer's output, with each top-level block's range found by
/// matching its own serialization in order. The text is exactly what the
/// writer produces for the whole document.
fn canonical_with_layout(doc: &EditorDocument) -> (String, Vec<(BlockId, std::ops::Range<usize>)>) {
    let text = block(doc, doc.root);
    let mut layout = Vec::new();
    let mut cursor = 0;
    for id in doc.children(doc.root) {
        let repr = block(doc, *id);
        if repr.is_empty() {
            layout.push((*id, cursor..cursor));
            continue;
        }
        match text.get(cursor..).and_then(|rest| rest.find(&repr)) {
            Some(at) => {
                let start = cursor + at;
                layout.push((*id, start..start + repr.len()));
                cursor = start + repr.len();
            }
            None => layout.push((*id, cursor..cursor)),
        }
    }
    (text, layout)
}

/// Output ranges of the caret leaves under one top-level block, found by
/// serializing each leaf and matching it in order inside `text`.
pub(crate) fn leaf_layout(
    doc: &EditorDocument,
    id: BlockId,
    text: &str,
) -> Vec<(BlockId, std::ops::Range<usize>)> {
    let mut leaves = Vec::new();
    collect_leaves(doc, id, &mut leaves);
    let mut out = Vec::new();
    let mut cursor = 0;
    for leaf in leaves {
        let (repr, raw) = match doc.get(leaf).map(|entry| &entry.content) {
            Some(BlockContent::Inline(inline)) => {
                (inline_markdown(inline), Some(inline.text().to_owned()))
            }
            Some(BlockContent::Plain(_)) | Some(BlockContent::Atom(_)) => (block(doc, leaf), None),
            Some(BlockContent::Children(_)) | None => continue,
        };
        if repr.is_empty() && raw.as_deref().is_none_or(str::is_empty) {
            continue;
        }
        let found = text
            .get(cursor..)
            .and_then(|rest| {
                rest.find(&repr)
                    .or_else(|| raw.as_deref().and_then(|raw| rest.find(raw)))
            })
            .map(|ix| cursor + ix);
        let Some(found) = found else {
            continue;
        };
        let len = if text[found..].starts_with(&repr) {
            repr.len()
        } else {
            raw.as_deref().map_or(0, str::len)
        };
        let end = found + len;
        out.push((leaf, found..end));
        cursor = end;
    }
    out
}

fn collect_leaves(doc: &EditorDocument, id: BlockId, out: &mut Vec<BlockId>) {
    match doc.get(id).map(|entry| &entry.content) {
        Some(BlockContent::Children(children)) => {
            for child in children {
                collect_leaves(doc, *child, out);
            }
        }
        Some(_) => out.push(id),
        None => {}
    }
}

/// Map a byte offset into one inline leaf's serialized Markdown back to its
/// native byte offset. Markdown punctuation the writer inserted is skipped,
/// and an escaped native character maps from its backslash.
pub(crate) fn native_offset_for_inline(inline: &InlineText, source: &str, offset: usize) -> usize {
    inline_offset_map(inline, source)
        .iter()
        .rev()
        .find(|(_, start)| *start <= offset)
        .map(|(native, _)| *native)
        .unwrap_or(0)
}

/// Pair every native byte offset of an inline leaf with the source offset it
/// came from, in ascending native order, with the leaf's end last. A host that
/// keeps a flat source buffer uses this to translate between the two without
/// serializing the document once per query.
pub(crate) fn inline_offset_map(inline: &InlineText, source: &str) -> Vec<(usize, usize)> {
    let mut map = vec![(0usize, 0usize)];
    let mut native = 0;
    let mut cursor = 0;
    for (range, _, atom) in inline.pieces() {
        if let Some(atom) = atom {
            let piece = match atom {
                InlineAtom::Custom(node) => custom_markdown(node),
                InlineAtom::Image(image) => {
                    let alt = image.alt.as_deref().unwrap_or_default();
                    format!("![{alt}]({})", markdown_destination(&image.url.to_string()))
                }
            };
            if let Some(found) = source.get(cursor..).and_then(|rest| rest.find(&piece)) {
                cursor += found;
                map.push((native, cursor));
                cursor += piece.len();
            }
            native += range.len();
            map.push((native, cursor));
            continue;
        }
        for (ix, ch) in inline.text()[range.clone()].char_indices() {
            let found = source
                .get(cursor..)
                .and_then(|rest| rest.char_indices().find(|(_, c)| *c == ch))
                .map(|(found, _)| cursor + found);
            if let Some(found) = found {
                let start = if found > 0 && source.as_bytes()[found - 1] == b'\\' {
                    found - 1
                } else {
                    found
                };
                map.push((native + ix, start));
                cursor = found + ch.len_utf8();
            }
        }
        native += range.len();
    }
    map.push((native, source.len()));
    map
}

pub(crate) fn join_blocks(doc: &EditorDocument, ids: &[BlockId]) -> String {
    render_children(doc, ids)
        .into_iter()
        .map(|(_, text)| text)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Empty paragraphs are editing boundaries, especially at the end of a draft.
/// Preserve their separators so restoring then typing cannot join words.
fn render_children(doc: &EditorDocument, ids: &[BlockId]) -> Vec<(BlockId, String)> {
    ids.iter().map(|id| (*id, block(doc, *id))).collect()
}

fn block(doc: &EditorDocument, id: BlockId) -> String {
    let Some(entry) = doc.get(id) else {
        return String::new();
    };
    let children = doc.children(id);
    match (&entry.kind, &entry.content) {
        (BlockKindData::Root, _) => join_blocks(doc, children),
        (BlockKindData::Paragraph, BlockContent::Inline(inline)) => inline_markdown(inline),
        (BlockKindData::Heading { level }, BlockContent::Inline(inline)) => {
            let text = inline_markdown(inline);
            format!(
                "{} {}",
                "#".repeat(*level as usize),
                text.replace('\n', " ")
            )
        }
        (BlockKindData::Blockquote, _) => join_blocks(doc, children)
            .lines()
            .map(|line| {
                if line.is_empty() {
                    ">".to_string()
                } else {
                    format!("> {line}")
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        (BlockKindData::List { ordered, start }, _) => {
            let loose = children.iter().any(|item| {
                matches!(
                    doc.kind(*item),
                    Some(BlockKindData::ListItem { spread: true, .. })
                )
            });
            // An item with no content has no stable Markdown form (`-` under
            // a paragraph reads as a setext underline); skip it.
            children
                .iter()
                .map(|item| (*item, list_item(doc, *item, "- ")))
                // Bare empty items also retain a caret/editing boundary.
                .enumerate()
                .map(|(ix, (item, text))| {
                    if *ordered {
                        let marker = format!("{}. ", start.unwrap_or(1) as usize + ix);
                        // Render with the actual marker width so continuation
                        // indentation remains correct for multi-digit lists.
                        list_item(doc, item, &marker)
                    } else {
                        text
                    }
                })
                .collect::<Vec<_>>()
                .join(if loose { "\n\n" } else { "\n" })
        }
        (BlockKindData::ListItem { .. }, _) => list_item(doc, id, "- "),
        (BlockKindData::CodeBlock { lang, meta }, BlockContent::Plain(code)) => {
            // The final line ending below terminates the fence body. All
            // line endings already in `code` are semantic content.
            let mut info = lang.as_deref().unwrap_or_default().to_owned();
            if let Some(meta) = meta {
                info.push(' ');
                info.push_str(meta);
            }
            let delimiter = if info.contains('`') { '~' } else { '`' };
            let longest = code
                .split(|c| c != delimiter)
                .map(str::len)
                .max()
                .unwrap_or(0);
            let fence = delimiter.to_string().repeat(longest.max(2) + 1);
            format!("{fence}{info}\n{code}\n{fence}")
        }
        (BlockKindData::Table { aligns }, _) => {
            let mut lines = Vec::new();
            for (row_ix, row) in children.iter().enumerate() {
                let cells: Vec<String> = doc
                    .children(*row)
                    .iter()
                    .map(|cell| match doc.inline(*cell) {
                        // A soft line break in a cell is `<br>` (D13).
                        Some(inline) => inline_markdown(inline)
                            .replace("\\\n", "<br>")
                            .replace('\n', "<br>")
                            .trim()
                            .to_string(),
                        None => String::new(),
                    })
                    .collect();
                let width = cells.len();
                lines.push(format!("| {} |", cells.join(" | ")));
                if row_ix == 0 {
                    let delimiters: Vec<&str> = (0..width)
                        .map(|ix| match aligns.get(ix).copied().unwrap_or_default() {
                            ColumnAlign::None => "---",
                            ColumnAlign::Left => ":---",
                            ColumnAlign::Center => ":---:",
                            ColumnAlign::Right => "---:",
                        })
                        .collect();
                    lines.push(format!("| {} |", delimiters.join(" | ")));
                }
            }
            lines.join("\n")
        }
        (BlockKindData::HorizontalRule, _) => "---".to_string(),
        // Documented lossiness: a Markdown hard break is an inline concern on
        // main; only the HTML `<br>` block form survives.
        (BlockKindData::Break { html }, _) => {
            if *html {
                "<br>".to_string()
            } else {
                String::new()
            }
        }
        (
            BlockKindData::Definition {
                identifier,
                url,
                title,
            },
            _,
        ) => match title {
            Some(title) => format!(
                "[{identifier}]: {} {}",
                markdown_destination(url),
                markdown_title(title)
            ),
            None => format!("[{identifier}]: {}", markdown_destination(url)),
        },
        (BlockKindData::Custom, BlockContent::Atom(AtomData::Custom(node))) => {
            custom_markdown(node)
        }
        // Documented lossiness: `Unknown` has no source to write back.
        _ => String::new(),
    }
}

/// A list item with continuation lines indented by the marker width.
fn list_item(doc: &EditorDocument, item: BlockId, marker: &str) -> String {
    let (checked, spread) = match doc.kind(item) {
        Some(BlockKindData::ListItem { checked, spread }) => (*checked, *spread),
        _ => (None, false),
    };
    let children = doc.children(item);
    let mut body = String::new();
    // A leading empty subparagraph would terminate a bare list marker and
    // spill the actual body outside the item. Normalize only that prefix;
    // trailing edit boundaries and nonempty terminal spaces remain intact.
    let children = render_children(doc, children)
        .into_iter()
        .skip_while(|(_, text)| text.is_empty())
        .collect::<Vec<_>>();
    for (ix, (child, text)) in children.iter().enumerate() {
        if ix > 0 {
            let prev_is_list = matches!(
                doc.kind(children[ix - 1].0),
                Some(BlockKindData::List { .. })
            );
            let is_list = matches!(doc.kind(*child), Some(BlockKindData::List { .. }));
            // A bare nested marker cannot interrupt a paragraph; without a
            // blank line it becomes literal body text on restore.
            let bare_nested = is_list
                && doc.children(*child).first().is_some_and(|item| {
                    doc.children(*item).iter().all(|leaf| {
                        matches!(doc.kind(*leaf), Some(BlockKindData::Paragraph))
                            && doc
                                .inline(*leaf)
                                .is_some_and(|inline| inline.text().trim().is_empty())
                    })
                });
            // Two paragraphs in a row need a blank line, or they merge.
            body.push_str(
                if spread || bare_nested || (!is_list && !prev_is_list) || prev_is_list {
                    "\n\n"
                } else {
                    "\n"
                },
            );
        }
        body.push_str(text);
    }
    let checkbox = match checked {
        Some(true) => "[x] ",
        Some(false) => "[ ] ",
        None => "",
    };
    let indent = " ".repeat(marker.len());
    let mut out = String::new();
    for (ix, line) in format!("{checkbox}{body}").split('\n').enumerate() {
        if ix == 0 {
            out.push_str(marker);
            out.push_str(line);
        } else {
            out.push('\n');
            if !line.is_empty() {
                out.push_str(&indent);
                out.push_str(line);
            }
        }
    }
    out.trim_end_matches('\n').to_string()
}

// Inline content goes through `MarkdownSource`, then line starts that
// would read as block syntax are escaped.

pub(crate) fn inline_markdown(inline: &InlineText) -> String {
    let mut source = MarkdownSource::with_options(editor_source_options());
    for (range, marks, atom) in inline.pieces() {
        match atom {
            Some(InlineAtom::Custom(node)) => source.push_marked(&custom_markdown(node), marks),
            Some(InlineAtom::Image(image)) => {
                let alt = image.alt.as_deref().unwrap_or_default();
                let markdown = match &image.title {
                    Some(title) => format!(
                        "![{alt}]({} {})",
                        markdown_destination(&image.url.to_string()),
                        markdown_title(title)
                    ),
                    None => format!("![{alt}]({})", markdown_destination(&image.url.to_string())),
                };
                source.push_marked(&markdown, marks)
            }
            None => source.push_literal(&inline.text()[range], marks),
        }
    }
    // Markdown drops a paragraph's edge whitespace; leaving it in would shift
    // the content column of a list item.
    source
        .finish()
        .split('\n')
        .map(escape_line_start)
        .collect::<Vec<_>>()
        .join("\n")
}

fn escape_line_start(line: &str) -> String {
    let trimmed = line.trim_start();
    let lead = &line[..line.len() - trimmed.len()];
    let first = trimmed.chars().next();
    if matches!(first, Some('#' | '-' | '+' | '=')) {
        return format!("{lead}\\{trimmed}");
    }
    let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && matches!(trimmed[digits..].chars().next(), Some('.' | ')')) {
        return format!("{lead}{}\\{}", &trimmed[..digits], &trimmed[digits..]);
    }
    line.to_string()
}

/// The Markdown a custom node round-trips as: its own Markdown when it has
/// one, else its text.
fn custom_markdown(node: &gpui_kit::base::text::MarkdownNode) -> String {
    if node.as_markdown().is_empty() {
        node.as_text().to_string()
    } else {
        node.as_markdown().to_string()
    }
}
