# Patch set

This branch starts from `gpui-kit-markdown-editor` 0.4.1 by
`wabzqem/gpui-kit-markdown-editor`, Apache-2.0, and releases its changes as
0.5.0. The licence stays in `LICENSE-APACHE`.

The patches change how a document is loaded, edited and handed back:

- Each imported block keeps its source byte span, and `source()` copies
  unedited blocks from the loaded source. Only blocks an edit touched go
  through the canonical writer, so a save leaves bytes it never edited alone.
- `BlockEditorState::new_with_extensions` and `with_markdown_extensions` take
  the caller's `MarkdownExtensions`, so frontmatter, callouts, math and other
  plugins parse the same way a reader parses them.
- `position_at_source_offset` and `replace_source_range` map between source
  bytes and block positions for hosts that keep a flat buffer, such as a vim
  adapter.
- `rendered_lines` and `frame_paints` expose the lines the editor paints, one
  per soft-wrapped row and per table cell, with a map back to source bytes.
- `set_block_caret` draws a hollow block caret around the character under it,
  which is what normal-mode editing wants.
- Wiki links, embeds and Markdown links import as inline atoms the host
  renders (`WIKILINK_NAME`, `EMBED_NAME`, `EMBED_BLOCK_NAME`, `LINK_NAME`), so
  a click reaches the host and a save writes the written form back.

The patch set keeps upstream formatting and lint levels.
