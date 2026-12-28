# Cove Assistant and outside agents

The Assistant panel and the optional Model Context Protocol (MCP) relay share [one registry](../crates/prev-app/src/app/tools.rs) with 13 tools. The panel offers the tools that fit the open document. For example, it can search a Markdown note or show a figure from a PDF. Its only markup tools are `highlight` and `add_note`.

## Tools

| Tool | What it does |
| --- | --- |
| `list_windows` | Lists open documents with window numbers, document IDs, tab positions, focus and active status. |
| `document_info` | Reports PDF pages and metadata, image dimensions and frames, or Markdown word and line counts. |
| `page_text` | Reads one PDF page with line positions or returns the full Markdown source. |
| `search` | Finds PDF matches and their positions or matching Markdown lines. |
| `current_view` | Reports what is in view, including PDF page, zoom and selected text where available. |
| `list_annotations` | Lists marks on a PDF or one of its pages. |
| `form_fields` | Reads PDF field names, values, choices and positions. |
| `render_page` | Returns a PNG of a PDF page with its annotations. |
| `render_image` | Returns a PNG of the current image with edits and markup. |
| `go_to_page` | Shows a numbered PDF page or image. Numbering begins at 1. |
| `scroll_to` | Centers a point on a PDF page, optionally changing the zoom. |
| `highlight` | Marks PDF text by phrase or area. Styles include highlight, underline, strikeout and squiggle. |
| `add_note` | Places a note at a point on a PDF page or on an image with its markup bar open. |

The [read](../crates/prev-app/src/app/tools/read.rs), [view](../crates/prev-app/src/app/tools/view.rs) and [markup](../crates/prev-app/src/app/tools/markup.rs) definitions give the accepted arguments. PDF coordinates are points from the top left, increasing downward. Image markup uses pixels and page 1. Export the marked picture to keep the notes in an image file.

## Choosing a document

The panel defaults to its own document. With multiple windows, it can request the list and name a target. A call can give either `doc` for a particular tab or `window` for the active tab in that window. Outside calls without either use the focused window, falling back to the first window if necessary. Select the target tab before changing its view or adding markup. Read calls can name a background tab.

## Privacy and approval

The [panel](../crates/prev-app/src/app/assistant/panel/conversation.rs) runs calls one at a time and sends the results to the selected model. The model can receive filenames, selected text, page text, form answers and rendered pictures. Use an approved provider for private documents. [Model connections](../crates/prev-assist/src/lib.rs) support Anthropic, OpenAI, Google, Ollama and OpenAI-compatible servers.

The outside-agent approval settings apply to external calls. The panel runs requested tools directly. When outside control is enabled, Cove asks about a new agent and can also ask before it reads a document, changes the view or adds markup. The [agent controls](../crates/prev-app/src/app/agents.rs) handle those questions.

## Optional MCP relay

Build with `cargo build --release --locked -p prev --features mcp` to enable `prev --mcp`. The [relay](../crates/prev-app/src/mcp.rs) reads standard input, writes standard output and uses a [local control socket](../crates/prev-app/src/control.rs) to reach Cove. It starts Cove if needed. The default build does not include this relay.
