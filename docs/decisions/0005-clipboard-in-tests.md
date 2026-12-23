# ADR 0005: Tests have a clipboard of their own

Date: 2026-12-23. Status: accepted.

## Decision

In a test build each test thread copies to and pastes from a store of its own,
never Windows' clipboard.

## Reasons

- Tests check what is copied, but must not read or replace what the person has on
  the clipboard, nor each other's.
- The switch is `prev_store::paths::ISOLATED_FOR_TESTS`, not `cfg(test)`, which is
  off for the library when another crate's tests use it.

## Consequence

The calls to Windows' own clipboard run only in the finished program, so copying
to another program and back has to be tried there.

## Where

`prev-chrome/src/paste/system.rs`.
