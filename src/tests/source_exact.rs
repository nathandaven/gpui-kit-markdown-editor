//! Source-exact saves and source-offset mapping for host adapters.
//!
//! Source exactness is opt-in: these tests ask for
//! [`SourceFidelity::PreserveUnedited`] and the rest of the suite runs on the
//! canonical default.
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
First paragraph with a [link](https://example.test) and inline math $e^{i\\pi} = -1$.\n\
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
    let mut editor = preserving(FIXTURE);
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
    assert!(editor.source().contains("[link](https://example.test)"));
    assert!(editor.source().contains("> [!note]"));
    assert!(editor.source().contains("$$"));
    assert_eq!(editor.doc().check_invariants(), Ok(()));
}

#[test]
fn caller_extensions_keep_frontmatter_and_math_unedited() {
    let extensions = MarkdownExtensions::default().frontmatter();
    let mut editor = model_options(FIXTURE, extensions, SourceFidelity::PreserveUnedited, None);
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

const TABLE_AND_TAIL: &str = "| a | b |\n| :-- | --: |\n| 1 | 2 |\n\ntail";

fn edit_tail(editor: &mut BlockEditorModel) {
    let leaf = editor
        .document()
        .leaves()
        .find(|leaf| leaf.text() == Some("tail"))
        .unwrap()
        .id();
    editor
        .set_selection(BlockSelection::caret(BlockPosition::new(leaf, 0)))
        .unwrap();
    editor.insert_text("x", EditOrigin::Typing).unwrap();
}

#[test]
fn canonical_is_the_default_and_writes_every_block() {
    let mut editor = model(TABLE_AND_TAIL);
    edit_tail(&mut editor);
    assert!(
        editor.source().starts_with("| a | b |\n| :--- | ---: |"),
        "the default normalizes the untouched table: {:?}",
        editor.source()
    );
}

#[test]
fn preserve_keeps_the_table_an_edit_did_not_touch() {
    let mut editor = preserving(TABLE_AND_TAIL);
    edit_tail(&mut editor);
    assert!(
        editor.source().starts_with("| a | b |\n| :-- | --: |"),
        "the table keeps its loaded bytes: {:?}",
        editor.source()
    );
    assert!(editor.source().ends_with("xtail"));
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
fn source_offset_at_position_inverts_the_mapping() {
    let source = "alpha\n\nbeta\n\n# heading";
    let editor = preserving(source);
    let target = editor.position_at_source_offset(source.len() - 3).unwrap();
    assert!(editor.source_offset_at_position(target).is_some());
    assert!(
        editor
            .source_offset_at_position(BlockPosition::new(target.block, 0))
            .is_some()
    );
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

#[test]
fn layouts_cover_blocks_and_leaves_in_order() {
    let editor = preserving("# T\n\n| a | b |\n| --- | --- |\n| c | d |");
    let blocks = editor.source_layout();
    assert_eq!(blocks.len(), 2, "a heading and a table: {blocks:?}");
    for pair in blocks.windows(2) {
        assert!(pair[0].1.end <= pair[1].1.start);
    }
    let leaves = editor.source_leaf_layout();
    assert!(
        leaves.len() >= 3,
        "the heading and both table cells: {leaves:?}"
    );
    for (_, range) in &leaves {
        assert!(range.start < range.end, "a leaf covers text: {range:?}");
    }
}
