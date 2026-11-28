//! Caller Markdown extensions parse, render and round-trip.

use super::*;
use crate::{BlockEditor, BlockEditorState};
use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, Window, div,
};
use gpui_kit::base::text::{MarkdownExtensions, MarkdownNode};

/// A block plugin for `<aside>...</aside>` that writes the source back.
fn aside_extensions() -> MarkdownExtensions {
    use ::markdown::mdast::Node;

    MarkdownExtensions::default()
        .block_parser(|node: &Node, cx| {
            let Node::Html(html) = node else {
                return None;
            };
            if !html.value.contains("<aside") {
                return None;
            }
            let source = cx.node_source(node)?;
            Some(
                MarkdownNode::new("aside", ())
                    .text(source.to_owned())
                    .markdown(source.to_owned()),
            )
        })
        .block_renderer("aside", |node: &MarkdownNode, _, _| {
            div().child(node.as_text().to_owned())
        })
}

const ASIDE: &str = "before\n\n<aside>note</aside>\n\nafter";

#[test]
fn a_custom_block_parses_and_round_trips_through_source() {
    let editor = BlockEditorModel::from_markdown(ASIDE, aside_extensions()).unwrap();
    let kinds: Vec<BlockKind> = editor.document().leaves().map(|leaf| leaf.kind()).collect();
    assert!(
        kinds.contains(&BlockKind::Custom),
        "the caller's plugin claimed the aside: {kinds:?}"
    );
    assert_eq!(editor.source(), ASIDE);
}

struct Root(Entity<BlockEditorState>);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(BlockEditor::new(&self.0))
    }
}

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        window.simulate_next_frame(cx);
    });
}

#[gpui::test]
fn builder_extensions_reach_parsing_and_rendering(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let (root, cx) = cx.add_window_view(|window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new(window, cx)
                .with_extensions(aside_extensions())
                .with_source(ASIDE)
        }))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    cx.update(|window, cx| {
        window.focus(&editor.read(cx).focus_handle.clone(), cx);
    });
    draw(cx);
    assert_eq!(
        editor.read_with(cx, |editor, _| editor.source()),
        ASIDE,
        "with_extensions parses and renders the caller's plugin"
    );
}

#[gpui::test]
fn new_with_extensions_parses_before_the_source_loads(cx: &mut TestAppContext) {
    cx.update(crate::init_for_tests);
    let (root, cx) = cx.add_window_view(|window, cx| {
        Root(cx.new(|cx| {
            BlockEditorState::new_with_extensions(window, cx, aside_extensions()).with_source(ASIDE)
        }))
    });
    let editor = root.read_with(cx, |root, _| root.0.clone());
    cx.update(|window, cx| {
        window.focus(&editor.read(cx).focus_handle.clone(), cx);
    });
    draw(cx);
    assert_eq!(editor.read_with(cx, |editor, _| editor.source()), ASIDE);
}
