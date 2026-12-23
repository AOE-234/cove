# ADR 0004: Photo colour

Date: 2026-12-23, for Windows; the choice was made on 2026-12-03. Status: accepted.

## Decision

- **Editing and saving keep the photo's own colours.** The editor and the writer
  work on source RGB with its profile.
- **Only the picture on screen is converted.** What Cove draws into carries no
  colour profile, so its numbers are shown as the display's own. A wide-gamut
  photo therefore gets a separate copy in the main display's colours, or in sRGB
  when Windows names no profile for it. That copy never goes back into the editor.

## Alternatives rejected

Converting on load: every save would lose the colours outside sRGB.

## Where

`prev-image/src/system/mod.rs` (`DisplayProfile`), `prev-windows/src/display.rs`.
