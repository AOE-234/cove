# The assistant

A chat panel beside the document. It answers about the open file with a model
the reader adds in Settings: one of Anthropic, OpenAI or Google with an API key,
or a server such as Ollama. Cove holds no model of its own.

## How it fits together

- **The tools** (`crates/prev-app/src/app/tools.rs` and `tools/`). Each has a
  name, a kind, an input schema, a description the model reads, and a function
  that runs it against a window and answers with text, JSON or a PNG.
- **The models** (`crates/prev-assist`). It speaks to each provider's own
  interface directly, over Windows' `WinHTTP`. A chat runs on a thread of its
  own; replies stream back, and the tool calls in them run one at a time on the
  panel's window. Nothing is sent to an address other than the one asked.
- **Keys** are in Windows Credential Manager, once for each provider. The
  settings file holds the rest.
- **Small requests.** Every request carries the tools that work on this file, the
  instructions and the chat so far. Each message starts with the page in view and
  the selected text. A chat only grows, so the provider can read its start from
  its cache. Leaving out old tool results was tried and cost more than it saved.
- **Long chats.** Where the model's context is known (a local server's, or one
  chosen in Settings), a chat that nearly fills it is summarized, and the panel
  says so. One that is refused as too long goes again once without its old long
  tool results.
- **Tests** play back each provider's replies from a local server
  (`crates/prev-assist/tests`). Those that need a key, a running Ollama or the
  Credential Manager are run by hand. `PREV_ASSIST_LOG` names a file that gets a
  line for each request: sizes, tokens and time, never what was said.

## The tools

| Kind | Tools |
|---|---|
| Read | `list_windows`, `document_info`, `page_text`, `search`, `current_view`, `list_annotations`, `form_fields`, `render_page`, `render_image` |
| View | `go_to_page`, `scroll_to` |
| Mark up | `highlight`, `add_note` |

Places are in page points. Highlights and notes are put where the text is, not
where a model guesses. Each change is one step of Undo and saves by itself.

## Agents outside Cove

Built with the feature `mcp`, `--mcp` serves the same tools over standard input
and output with `rmcp`, and passes each call to the running Cove over a named
pipe only the same person and administrators can write to. Cove asks before it lets a new agent in, and
Settings chooses what it asks about after that. Nothing listens on the network.
The packed program is built without this.
