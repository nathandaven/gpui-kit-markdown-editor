//! Wiki links: `[[target]]` and `[[target|display]]` become inline atoms and
//! write back as the same brackets.

use super::*;
use crate::{Wikilink, inline::InlineAtom};

/// The first wiki link atom in the first caret leaf: its byte range and data.
fn first_link(editor: &BlockEditorModel) -> (std::ops::Range<usize>, Wikilink) {
    let leaf = editor.document().leaves().next().expect("a leaf").id();
    let inline = editor.doc().inline(leaf).expect("inline text");
    let (range, _, atom) = inline
        .pieces()
        .find(|(_, _, atom)| {
            matches!(atom, Some(InlineAtom::Custom(node)) if node.name() == crate::WIKILINK_NAME)
        })
        .expect("a wiki link atom");
    let Some(InlineAtom::Custom(node)) = atom else {
        unreachable!("the found atom is the wiki link");
    };
    let link = node.data::<Wikilink>().expect("the atom carries a link");
    (range, link.clone())
}

#[test]
fn a_wikilink_becomes_an_atom_over_the_written_target() {
    let editor = model("Opened [[projects/demo/plan]] to check.");
    let (range, link) = first_link(&editor);
    assert_eq!(link.target, "projects/demo/plan");
    assert_eq!(link.display, "projects/demo/plan");
    assert_eq!(range, 7..10, "the atom is one placeholder character");
    assert_eq!(editor.source(), "Opened [[projects/demo/plan]] to check.");
}

#[test]
fn an_alias_shows_the_alias_and_keeps_the_written_target() {
    let editor = model("see [[plan|the plan]] now");
    let (_, link) = first_link(&editor);
    assert_eq!(link.target, "plan");
    assert_eq!(link.display, "the plan");
    assert_eq!(editor.source(), "see [[plan|the plan]] now");
}

#[test]
fn editing_next_to_a_link_keeps_the_brackets() {
    let mut editor = model("see [[plan|the plan]] now");
    let block = editor.document().leaves().next().unwrap().id();
    editor
        .set_selection(BlockSelection::caret(BlockPosition::new(block, 7)))
        .unwrap();
    editor.insert_text("!", EditOrigin::Typing).unwrap();
    assert_eq!(editor.source(), "see [[plan|the plan]]! now");
}

#[test]
fn an_unclosed_bracket_and_a_nested_bracket_stay_plain() {
    for source in ["[[plan", "[[a[b]]", "[[|alias]]", "[[]]"] {
        let editor = model(source);
        let leaf = editor.document().leaves().next().expect("a leaf");
        assert_eq!(
            leaf.text(),
            Some(source),
            "{source:?} is not a wiki link and must stay text"
        );
        assert_eq!(editor.source(), source);
    }
}

#[test]
fn a_heading_target_keeps_the_written_text_and_the_whole_target() {
    let editor = model("[[notes/plan#Done]]");
    let (_, link) = first_link(&editor);
    assert_eq!(link.target, "notes/plan#Done");
    assert_eq!(editor.source(), "[[notes/plan#Done]]");
}

#[test]
fn a_list_of_wikilinks_round_trips() {
    let source = "- [[notes/linking]] holds one.\n- [[notes/embeds]] embeds one.\n";
    let editor = model(source);
    assert_eq!(editor.source(), source);
}

#[test]
fn an_inline_embed_becomes_an_atom_and_keeps_its_source() {
    for written in [
        "see ![[attachments/diagram.png]] here",
        "see ![[plan|the plan]] here",
    ] {
        let editor = model(written);
        let leaf = editor.document().leaves().next().expect("a leaf").id();
        let inline = editor.doc().inline(leaf).expect("inline text");
        let found = inline.pieces().find_map(|(_, _, atom)| match atom {
            Some(InlineAtom::Custom(node)) if node.name() == crate::EMBED_NAME => Some(node),
            _ => None,
        });
        assert!(found.is_some(), "{written} is an embed atom");
        assert_eq!(editor.source(), written);
    }
}

#[test]
fn a_lone_embed_becomes_a_block_and_keeps_its_source() {
    let written = "![[attachments/diagram.png]]";
    let editor = model(written);
    let leaf = editor.document().leaves().next().expect("a leaf");
    assert_eq!(leaf.kind(), crate::BlockKind::Custom);
    assert_eq!(editor.source(), written);
}

#[test]
fn an_embed_block_expands_to_its_written_text() {
    let mut editor = model("![[plan]]");
    let block = editor.document().leaves().next().expect("a leaf").id();
    assert!(editor.expand_block(block));
    assert_eq!(editor.source(), "![[plan]]");
    let leaf = editor.document().leaves().next().expect("a leaf");
    assert_eq!(leaf.kind(), crate::BlockKind::Paragraph);
}
