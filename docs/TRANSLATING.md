# Translating Cove

All text is in `i18n/<language>/prev.ftl`, one file for each language, in
[Project Fluent](https://projectfluent.org/fluent/guide/)'s format.
`i18n/en/prev.ftl` is the source, and its comments say what each message is for.
A message another language lacks shows in English. So does one nobody has looked
at since the English changed its meaning, if you take it out: better that than a
sentence that is no longer true.

## Adding a language

1. Make a folder named for the language's tag, such as `i18n/he`.
2. Copy the messages of `i18n/en/prev.ftl` into it, without the comments, and
   translate what is after each `=`. Never copy English text as it is: it would
   stay when the English changes. `language-name` is the language's name in
   itself, such as Deutsch.
3. Choose the language in Settings.
4. The `i18n` tests in `prev-chrome` check that the file loads and fits the
   English one.

`i18n/en-GB` holds only what British English spells differently.

## Words

- Use the words Windows and its programs use in that language, such as those for
  File, Paste, Maximize and Exit, and the same word each time.
- Names stay as they are: Cove, Anthropic, Ollama and the like.
- Keep `{ $name }` and move it where the language needs it.
- `{ $count -> … }` chooses by number. Use the plural forms of the language
  (`zero`, `one`, `two`, `few`, `many`, `other`) and mark one with `*`. A line
  that is only `}` closes a message; one too many breaks the file there without a
  word.

## In the code

- `fl!("key", count = pages)` shows a message. The build fails when the English
  file lacks the key.
- Never join translated pieces into a sentence.
- What goes into files (annotation subjects, form values) and logs stays English.
- `prev-pdf`, `prev-image` and `prev-store` have no text: they return typed errors,
  and `i18n::Describe::describe()` words them.
- `i18n::right_to_left()` tells the direction. Panels, dialogs and menus mirror
  when built with `ui::dir`'s `row!`, `column!` and `line!`; a bar does not, while
  it holds `ui::dir::fixed()`.
- Text fields align with `ui::dir::input_align(value)`: by their own text, or
  while empty by the keyboard layout.
