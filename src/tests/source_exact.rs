//! Source-exact saves and source-offset mapping for host adapters.
use super::*;
use gpui_kit::base::text::MarkdownExtensions;

const FIXTURE: &str = "---\n\
title: Source exact\n\
tags:\n  - test\n\
aliases:\n  - One edit only\n\
---\n\
\n\
# Heading\n\
\n\
First paragraph with a [[wikilink]] and inline math $e^{i\\pi} = -1$.\n\
\n\
> [!note]\n\
> A callout that must survive.\n\
\n\
> a plain quote\n\
> on two lines\n\
\n\
$$\n\
\\int_0^1 x^2 dx = \\frac{1}{3}\n\
$$\n\
\n\
| a | b |\n\
| --- | --- |\n\
| 1 | 2 |\n\
\n\
- one\n  - nested\n    - deeper\n\
\n\
Edit this paragraph.\n";

#[test]
fn one_paragraph_edit_leaves_every_other_byte_identical() {
    let mut editor = model(FIXTURE);
    let leaf = editor
        .document()
        .leaves()
        .find(|leaf| leaf.text() == Some("Edit this paragraph."))
        .unwrap()
        .id();
    editor
        .set_selection(BlockSelection::caret(BlockPosition::new(leaf, 0)))
        .unwrap();
    editor.insert_text("changed ", EditOrigin::Typing).unwrap();

    let expected = FIXTURE.replace("Edit this paragraph.", "changed Edit this paragraph.");
    assert_eq!(editor.source(), expected);
    assert!(editor.source().contains("[[wikilink]]"));
    assert!(editor.source().contains("> [!note]"));
    assert!(editor.source().contains("$$"));
    assert_eq!(editor.doc().check_invariants(), Ok(()));
}

#[test]
fn caller_extensions_keep_frontmatter_and_math_unedited() {
    let extensions = MarkdownExtensions::default().frontmatter();
    let mut editor = BlockEditorModel::from_markdown(FIXTURE, extensions).unwrap();
    let leaf = editor
        .document()
        .leaves()
        .find(|leaf| leaf.text() == Some("Edit this paragraph."))
        .unwrap()
        .id();
    editor
        .set_selection(BlockSelection::caret(BlockPosition::new(leaf, 5)))
        .unwrap();
    editor.insert_text("short ", EditOrigin::Typing).unwrap();
    let source = editor.source();
    assert!(source.starts_with("---\ntitle: Source exact"));
    assert!(source.ends_with("Edit short this paragraph.\n"));
}

#[test]
fn position_at_source_offset_maps_paragraph_bytes() {
    let editor = model("alpha\n\nbeta");
    let start = editor.position_at_source_offset("alpha\n\n".len()).unwrap();
    assert_eq!(editor.doc().leaf_text(start.block), Some("beta"));
    assert_eq!(start.offset, 0);
    let middle = editor
        .position_at_source_offset("alpha\n\nbe".len())
        .unwrap();
    assert_eq!(middle.block, start.block);
    assert_eq!(middle.offset, 2);
    assert_eq!(editor.doc().leaf_text(middle.block), Some("beta"));
}

#[test]
fn replace_source_range_edits_one_block_and_leaves_the_rest() {
    let mut editor = model("alpha\n\nbeta");
    editor.replace_source_range(0..5, "gamma").unwrap();
    assert_eq!(editor.source(), "gamma\n\nbeta");
    editor
        .replace_source_range(0.."gamma".len(), "delta")
        .unwrap();
    assert_eq!(editor.source(), "delta\n\nbeta");
    assert_eq!(editor.doc().check_invariants(), Ok(()));
}

#[test]
fn replace_source_range_can_span_blocks() {
    let mut editor = model("alpha\n\nbeta");
    editor
        .replace_source_range(0.."alpha\n\nbeta".len(), "one")
        .unwrap();
    assert_eq!(editor.source(), "one");
    assert_eq!(editor.doc().check_invariants(), Ok(()));
}
