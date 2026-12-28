# Translating Cove

Cove keeps its translated messages in `i18n/<language>/prev.ftl`, one
[Project Fluent](https://projectfluent.org) file per language. Use
`i18n/en/prev.ftl` as the English source.

## Adding a language

1. Make a folder named for the language's tag, such as `i18n/he` for
   Hebrew or `i18n/pt-BR` for Brazilian Portuguese.
2. Copy `i18n/en/prev.ftl` into it and translate the text after each `=`.
   Keep the keys (before `=`) as they are. `language-name` is the
   name Settings shows in that language, such as Deutsch or עברית.
3. Try it with `PREV_LANG=he cargo run -p prev -- some.pdf`, which wins over
   Settings.
4. Run `cargo test -p prev-chrome i18n`, which checks that the file loads and
   matches the English one.
5. Once every message is translated, add the tag to `FINISHED` in
   `crates/prev-chrome/src/i18n.rs`. Until then only the explicit
   `PREV_LANG` override makes a draft available.

The default build includes the draft catalogs for testing. Cove offers
English and British English in Settings. Missing messages fall back to
English, so a regional variant needs only the messages that differ.
For instance, `i18n/en-GB` supplies British spellings such as colour.
A build without the `all-locales` feature includes only English.

## Words

- Use the technical terms the language's own software and documentation
  use, such as for API key, token, model, server, address and the
  system's keychain, rather than a word-for-word coinage, and the same
  term each time it comes up.
- Keep names such as Cove, Anthropic, OpenAI, Google and Ollama
  unchanged.
- Short labels, such as buttons and menu entries, stay short.

## The format

```
# A comment for translators, about the message below it.
pdf-page-of = of { $count }

pages-copied = { $count ->
    [one] Copied { $count } page.
   *[other] Copied { $count } pages.
}
```

- `{ $name }` is a value Cove fills in, such as a page number or a file
  name. Keep it, and move it wherever the language needs it.
- `{ $count -> … }` chooses a variant by number. Each language uses its
  own plural categories (`zero`, `one`, `two`, `few`, `many`, `other`).
  Add the ones your language needs, and mark the default with `*`.
- Multi-line messages continue on indented lines.

The [Fluent syntax guide](https://projectfluent.org/fluent/guide/) has the
rest.

## For developers

- Show text with `crate::fl!("key")`, or `prev::fl!("key")` in the app's
  binary, and pass values as `fl!("key", count = pages)`. The macro fails
  the build when the key is missing from the English file.
- Add new keys to `i18n/en/prev.ftl`, in the section for that part of the
  interface, with a `#` comment when a translator needs context.
- Give each sentence one message with variables so translators can reorder it.
- Cove keeps PDF annotation subjects, form values and log messages in English.
  Translate the names Cove suggests for exported or dragged files.
- Cove’s libraries (`prev-pdf`, `prev-image`, `prev-store`) return typed errors
  and data. Use `i18n::Describe::describe()` for a translated error and
  `i18n::format_name()` for an image format. Keep `to_string()` for logs.
