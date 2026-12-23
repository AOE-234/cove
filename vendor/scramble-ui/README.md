# scramble-ui

Cove's interface library: Material Design 3 Expressive for
[iced](https://iced.rs), on Windows. It holds the color schemes, type scale,
icons, shapes, motion, buttons, menus, popovers, fields, drop-downs and resize
handles, and reads Windows' accent color, animation setting and keyboard
language. Cove's own controls are in `prev-chrome`, which builds on this.

## Vendored crates

Cove uses changed copies of `iced_graphics` and `iced_widget`, in `vendor/`,
and of `winit`, in Cove's own `vendor/`. `vendor/PATCHES.md` says what was
changed and why. Cargo reads `[patch.crates-io]` only from the program being
built, so this crate's `Cargo.toml` and Cove's have the same section.

## Assistant models

`assistant` keeps the assistant's models in `scramble\assistant.toml`, beside
Cove's settings folder, and tells a running Cove when the file changes. The
keys are in Windows' Credential Manager, never in the file.

## Icons

`src/icon.rs` lists every icon Cove draws from the bundled icon fonts. After
adding one, rebuild the fonts:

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
