# Cove for Windows (test version)

Cove opens PDFs, photos, SVG drawings and Markdown, and lets you mark them up. It is free and open source. The
[Mac app](https://github.com/AOE-234/cove) came first. This branch holds the Windows version, one program for 64-bit
Windows 10 and 11.

**[Download the test version](https://github.com/AOE-234/cove/releases/tag/windows-v0.14.30-beta.1)** ·
[Tell us what went wrong](https://github.com/AOE-234/cove/issues/new?title=Windows%3A%20) ·
[Ask or suggest something](https://github.com/AOE-234/cove/discussions)

> **This is the first test version.** It passes its tests on GitHub's machines, which run Windows Server 2022 and 2025.
> We have not tried it on Windows 10 or 11 itself, and know of nobody who has used it on a PC of their own yet. Keep a
> copy of every file that matters while you try it.

## Start using it

1. Download **Cove.Setup.exe** from the page above and open it.
2. Windows does not know the program yet, because it has no paid signature. If it says **Windows protected your PC**,
   choose **More info**, then **Run anyway**. The page above says how to check the file first.
3. Choose **Install**. Cove goes into your own account and needs no administrator.

To make Cove the program that opens your PDFs, right-click a PDF, choose **Open with > Choose another app**, then
**Cove** and **Always**. To remove Cove, use Windows' own **Settings > Apps > Installed apps** (**Apps & features** on
Windows 10).

## What it does

- **PDF:** reading, search (also in scans, with Windows' own text recognition), highlights, pen, shapes, text boxes,
  notes, stamps, signatures, forms, redaction, moving and turning pages, export and printing.
- **Photos:** PNG, JPEG, HEIC, AVIF, WebP, TIFF, GIF, BMP, ICO, JPEG 2000 and camera RAW, with turning, cropping, color,
  markup and details.
- **SVG** drawings and **Markdown**, with diagrams, equations and editing.
- Tabs, Split View, the Folder Bar, earlier versions of a file (Revert To), a finger or a pen on the screen, and an
  optional assistant that uses a model of your own ([how it works](docs/ASSISTANT.md)).

Changes to a PDF, and turning, cropping or color changes to most photos, are saved by themselves into the file you
opened ([how](docs/decisions/0002-atomic-save-and-identity.md)). Save Markdown with **Ctrl+S**. Markup on a photo or an
SVG is kept only if you export or save a copy.

## Known limits

- It does not update itself. Look at the [releases](https://github.com/AOE-234/cove/releases) for newer test versions.
- How fast it is on Windows is not proven. There are only single measurements, from rented machines without a graphics
  card, with nothing before them to compare. Nobody has measured how smoothly it scrolls on a real screen.
- It has not been tried with a real printer, a real touch screen or pen, or a real memory stick. The tests imitate those.
- On a memory stick, replacing a file takes two steps. If you pull the stick out at that moment, the file can seem to be
  missing. The old and the new version may then be beside it, with names that start with a dot and end in `.tmp`. Copy both
  before you rename one back.
- Saving an edited HEIC photo leaves out its extra brightness and depth layers. The original stays in Revert To.
- Settings offers 38 languages. In most of them more than half the words are still English.
- It needs a 64-bit processor from Intel (about 2009 or later) or AMD (about 2012 or later). It has not been tried on
  Windows on ARM.

## Privacy

Cove has no accounts and no tracking, and this version does not look for updates. Your documents stay on your PC as you
read and edit. It uses the internet only when you ask it to:

- **The assistant**, if you set one up. The service you choose gets the text you select, the names of the files you have
  open, and what the assistant reads in them to answer you.
- **Links** you click open in your browser. So do Look Up on Google and Search with Google, with the words you selected. A
  picture or PDF you drop on Cove from a web page is downloaded, and may be kept in your Downloads folder.

On your PC, Cove keeps your settings, signatures, bookmarks, recent files and earlier versions of files you edited, in
`%LOCALAPPDATA%\Cove`. It also notes there how long each picture took to draw, in numbers only and up to 5 MB, and where
in the program it stopped if it ever crashes. It sends neither to anyone.

All of that stays when you remove Cove. If others use your Windows account:

- Before you remove Cove, take out the assistant's models in its Settings, if you added any. That also removes their keys
  from Windows Credential Manager, where they are named `scramble-assistant`.
- Afterwards, delete the folders `%LOCALAPPDATA%\Cove` and `%LOCALAPPDATA%\scramble`.

## Building

GitHub builds the program from this branch, on a Mac, and tries it on Windows:
[the workflow](.github/workflows/windows.yml) has every step. To build it yourself you need a Mac with Rust 1.99 or newer
for `x86_64-pc-windows-gnullvm`, [llvm-mingw](https://github.com/mstorsjo/llvm-mingw) on the `PATH` and the settings in
[the toolchain step](.github/actions/toolchain/action.yml). `packaging/windows/build-heif.zsh OUT` builds the libraries
for HEIC and AVIF once, and `COVE_HEIF_DIR` names that folder. Then:

```sh
PREV_PRODUCTION=1 cargo build --release -p prev --target x86_64-pc-windows-gnullvm
```

`target/x86_64-pc-windows-gnullvm/release/prev.exe` is all there is. Named `Cove.Setup.exe`, it offers to install itself;
`--install` and `--uninstall` do so at once. Without `PREV_PRODUCTION=1` it uses `Cove Dev` for its settings, and never
touches the installed one's.

| Feature | What it adds |
|---|---|
| `public-updates` | Looks for signed updates. No Windows release uses it yet |
| `mac-icons` | The Mac app's icons, from the file `COVE_MAC_ICONS` names. Apple allows those only on its own systems, so do not give such a program to anyone |
| `mcp` | `--mcp`, for AI agents outside Cove |
| `trials` | Ways to make the graphics card go away or Cove crash, for tests |

Nothing built here runs on the Mac. `packaging/windows/test` holds what tries it on Windows: `pack.py` builds the tests on
the Mac, `run_tests.py` runs them, and `drive.py` installs the program, uses it with mouse and keyboard, reads the files
it saved with another program's library, and removes it.

## The code

| Folder | What is in it |
|---|---|
| `crates/prev` | The program: its command line, start, icon and manifest |
| `crates/prev-app` | Windows, tabs, Start, Settings, the menu, installing and updating |
| `crates/prev-pdf-ui`, `prev-photo-ui`, `prev-markdown` | The viewers |
| `crates/prev-chrome` | What the viewers share: bars, menus, dialogs, dragging, printing, sharing |
| `crates/prev-pdf` | Reading and writing PDF, on MuPDF |
| `crates/prev-image`, `prev-heif` | Reading and writing photos |
| `crates/prev-store` | Saving files, settings, versions, bookmarks and recent files |
| `crates/prev-assist` | Talks to the assistant's models |
| `crates/prev-windows` | Every call to Windows, and nearly all unsafe code |
| `crates/prev-frame-timing` | The pace of drawing, and a record of it without any content |
| `crates/prev-test-kit` | Drives windows in tests without a screen |
| `i18n` | All text, in 38 languages ([translating](docs/TRANSLATING.md)) |
| `vendor` | Outside libraries with changes of our own ([which](vendor/PATCHES.md)), and the interface library, `scramble-ui` |
| `docs/decisions` | Why some things are as they are |

It began as a copy of the Mac app and stands apart from it since ([why](docs/decisions/0010-windows-apart.md)): nothing here
is built for a Mac, and the two are not merged.

## License

[GNU Affero General Public License 3.0 or later](LICENSE), as MuPDF asks. Cove is built on
[prev](https://github.com/scrambletools/prev) 2.4.2, whose name the code and its settings still use, with
[iced](https://iced.rs) for the interface and [MuPDF](https://mupdf.com) for PDF.
[docs/THIRD-PARTY.md](docs/THIRD-PARTY.md) lists everything built in and its license. The text of each is in
[docs/Licenses.txt](docs/Licenses.txt), which Cove also puts beside its program when you install it.
