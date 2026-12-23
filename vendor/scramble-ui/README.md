# scramble-ui

Cove's interface library for [iced](https://iced.rs): color schemes from a
seed, type scale, icons, shapes, motion, buttons, side sheets, popovers,
drop-downs, fields and resize handles, with the Mac's accent color and light
or dark appearance. It began as Scramble Tools'
[scramble-ui](https://github.com/scrambletools/scramble-ui), Material Design 3
Expressive for iced, and is now for the Mac only.

## Using it

Cargo applies `[patch.crates-io]` only in the top level workspace, so an app
using this crate carries the same patch section as this crate's `Cargo.toml`
(see `vendor/PATCHES.md`). The window toolkit, winit, is Cove's own copy in
`../source/vendor/winit`.

Load the fonts at startup with `scramble_ui::font::files()`, and set the
components' own label in the app's language with `scramble_ui::labels::set`.

## Assistant models

`scramble_ui::assistant` keeps the assistant's models in a file of its own,
`scramble/assistant.toml` in `~/Library/Application Support`, and `changes`
tells a running app when another program saved it. The keys are in the
keychain, under `keychain_service`.

## Icons

`src/icon.rs` lists every icon Cove draws. After adding one, rebuild the
subset fonts:

```
uv run --with fonttools scripts/build-fonts.py
```

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT license](LICENSE-MIT) at your option. The bundled fonts keep their own
licenses: Roboto Flex under the SIL Open Font License 1.1
(`assets/fonts/OFL.txt`), Material Symbols under Apache 2.0
(`assets/fonts/LICENSE-MaterialSymbols.txt`). The vendored iced crates are
MIT (`vendor/*/LICENSE`).
