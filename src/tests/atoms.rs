//! Host inline atoms: the scanner turns its own syntax into atoms that edit as
//! one unit and write back the text they came from.

use super::*;
use crate::inline::InlineAtom;

/// The first atom in the first caret leaf: its range, plugin name and data.
fn first_atom(editor: &BlockEditorModel) -> (std::ops::Range<usize>, String, Option<Mention>) {
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    let (range, _, atom) = inline
        .pieces()
        .find(|(_, _, atom)| atom.is_some())
        .expect("an atom");
    let Some(InlineAtom::Custom(node)) = atom else {
        panic!("the scanner's atom is a custom node");
    };
    let mention = node.data::<Mention>().cloned();
    (range, node.name().to_owned(), mention)
}

#[test]
fn a_scanned_span_becomes_one_editable_atom() {
    let editor = model_options(
        "hi @nathan there",
        MarkdownExtensions::default(),
        SourceFidelity::Canonical,
        Some(mention_scanner()),
    );
    let (range, name, data) = first_atom(&editor);
    assert_eq!(name, "mention");
    assert_eq!(
        data,
        Some(Mention {
            handle: "nathan".into()
        })
    );
    assert_eq!(range, 3..6, "the atom is one placeholder character");
    assert_eq!(editor.source(), "hi @nathan there");
}

#[test]
fn an_atom_round_trips_through_the_canonical_writer() {
    let scanner = Some(mention_scanner());
    for source in [
        "hi @nathan there",
        "- a list with @nathan in it",
        "# heading @nathan",
        "| a | b |\n| --- | --- |\n| @nathan | x |",
    ] {
        let editor = model_options(
            source,
            MarkdownExtensions::default(),
            SourceFidelity::Canonical,
            scanner.clone(),
        );
        assert_eq!(editor.source(), source);
    }
}

#[test]
fn editing_next_to_an_atom_keeps_its_written_source() {
    let mut editor = model_options(
        "hi @nathan there",
        MarkdownExtensions::default(),
        SourceFidelity::Canonical,
        Some(mention_scanner()),
    );
    let block = editor.document().leaves().next().unwrap().id();
    editor
        .set_selection(BlockSelection::caret(BlockPosition::new(block, 3)))
        .unwrap();
    editor.insert_text("!", EditOrigin::Typing).unwrap();
    assert_eq!(editor.source(), "hi !@nathan there");
}

#[test]
fn an_invalid_span_is_ignored_and_the_text_stays_plain() {
    let scanner: crate::InlineAtomScanner = std::sync::Arc::new(|text: &str| {
        // reversed, past the end, and inside the two bytes of `é`
        vec![
            crate::InlineAtomSpan::new(std::ops::Range { start: 4, end: 2 }, "broken", ()),
            crate::InlineAtomSpan::new(0..text.len() + 1, "broken", ()),
            crate::InlineAtomSpan::new(1..2, "broken", ()),
        ]
    });
    let editor = model_options(
        "é text",
        MarkdownExtensions::default(),
        SourceFidelity::Canonical,
        Some(scanner),
    );
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    assert!(inline.pieces().all(|(_, _, atom)| atom.is_none()));
    assert_eq!(editor.source(), "é text");
}

#[test]
fn overlapping_spans_keep_the_first_one() {
    let scanner: crate::InlineAtomScanner = std::sync::Arc::new(|text: &str| {
        vec![
            crate::InlineAtomSpan::new(0..3, "first", ()).text(&text[..3]),
            crate::InlineAtomSpan::new(2..5, "second", ()).text(&text[..5]),
        ]
    });
    let editor = model_options(
        "abcdef",
        MarkdownExtensions::default(),
        SourceFidelity::Canonical,
        Some(scanner),
    );
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    let names: Vec<String> = inline
        .pieces()
        .filter_map(|(_, _, atom)| match atom {
            Some(InlineAtom::Custom(node)) => Some(node.name().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(names, vec!["first"]);
    assert_eq!(editor.source(), "abcdef");
}

#[test]
fn without_a_scanner_the_syntax_stays_literal_text() {
    let editor = model("hi @nathan there");
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    assert!(inline.pieces().all(|(_, _, atom)| atom.is_none()));
    assert_eq!(editor.source(), "hi @nathan there");
}

#[test]
fn a_typed_mention_is_not_rescanned_until_the_source_is_loaded() {
    let mut editor = model_options(
        "",
        MarkdownExtensions::default(),
        SourceFidelity::Canonical,
        Some(mention_scanner()),
    );
    editor.insert_text("@nathan", EditOrigin::Typing).unwrap();
    assert_eq!(editor.source(), "@nathan");
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    assert!(
        inline.pieces().all(|(_, _, atom)| atom.is_none()),
        "the importer scans text, it does not watch what is typed"
    );
}
