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
    let mut editor = model_options(FIXTURE, extensions, SourceFidelity::PreserveUnedited);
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
