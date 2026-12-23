"""Writes docs/THIRD-PARTY.md, the libraries and fonts built into Cove with
their licenses, and docs/Licenses.txt, the text of each, which Cove puts
beside its program when it is installed. Run after changing dependencies, with
Cargo on the PATH and the folder packaging/windows/build-heif.zsh made:

    COVE_HEIF_DIR=FOLDER python3 scripts/third-party.py
"""

import json
import os
import re
import subprocess
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "docs" / "THIRD-PARTY.md"
TEXTS = ROOT / "docs" / "Licenses.txt"
KEPT = ROOT / "docs" / "licenses"
FONTS = ROOT / "crates/prev/assets/fonts"
MUPDF = ROOT / "vendor" / "mupdf-sys" / "mupdf"

# Where the text is of what is no Rust crate. KEPT holds those that come with
# none of the sources here.
FILES = {
    "MuPDF 1.27.2": [MUPDF / "COPYING"],
    "FreeType": [MUPDF / "thirdparty/freetype/LICENSE.TXT", KEPT / "FTL.txt"],
    "HarfBuzz": [MUPDF / "thirdparty/harfbuzz/COPYING"],
    "Gumbo": [MUPDF / "thirdparty/gumbo-parser/COPYING"],
    "jbig2dec": [MUPDF / "thirdparty/jbig2dec/LICENSE"],
    "Little CMS": [MUPDF / "thirdparty/lcms2/LICENSE"],
    "libjpeg": [KEPT / "IJG.txt"],
    "MuJS": [MUPDF / "thirdparty/mujs/COPYING"],
    "OpenJPEG": [MUPDF / "thirdparty/openjpeg/LICENSE"],
    "zlib": [MUPDF / "thirdparty/zlib/LICENSE"],
    "libc++, libunwind": [KEPT / "llvm.txt"],
    "winpthreads": [KEPT / "winpthreads.txt"],
    "mingw-w64 runtime": [KEPT / "mingw-w64 runtime.txt"],
    "hexf-parse 0.2.1": [KEPT / "CC0.txt"],
    "Roboto Flex": [FONTS / "OFL.txt"],
    "Dancing Script": [FONTS / "OFL-DancingScript.txt"],
    "Material Symbols Rounded": [FONTS / "LICENSE-MaterialSymbols.txt"],
    "Lucide": [KEPT / "Lucide.txt"],
    "Tabler Icons": [KEPT / "Tabler Icons.txt"],
}

# What is built in but not a Rust crate, or whose crate carries C code
# with a license of its own.
BUNDLED = [
    ("MuPDF 1.27.2", "AGPL-3.0-or-later", "PDF engine, with changes; see vendor/PATCHES.md", "https://mupdf.com"),
    ("FreeType", "FTL OR GPL-2.0-only", "in MuPDF: fonts", "https://freetype.org"),
    ("HarfBuzz", "MIT", "in MuPDF: the shapes of letters", "https://harfbuzz.github.io"),
    ("Gumbo", "Apache-2.0", "in MuPDF: styled text", "https://codeberg.org/gumbo-parser/gumbo-parser"),
    ("jbig2dec", "AGPL-3.0-or-later", "in MuPDF: scans", "https://jbig2dec.com"),
    ("Little CMS", "MIT", "in MuPDF: colours", "https://www.littlecms.com"),
    ("libjpeg", "IJG", "in MuPDF: JPEG pictures. This software is based in part on the work of the Independent JPEG Group", "https://ijg.org"),
    ("MuJS", "ISC", "in MuPDF: scripts in forms", "https://mujs.com"),
    ("OpenJPEG", "BSD-2-Clause", "in MuPDF: JPEG 2000 pictures", "https://www.openjpeg.org"),
    ("zlib", "Zlib", "in MuPDF: compression", "https://zlib.net"),
    ("libheif", "LGPL-3.0-or-later", "HEIC and AVIF photos", "https://github.com/strukturag/libheif"),
    ("libde265", "LGPL-3.0-or-later", "reading HEIC", "https://github.com/strukturag/libde265"),
    ("kvazaar", "BSD-3-Clause", "writing HEIC", "https://github.com/ultravideo/kvazaar"),
    ("libaom", "BSD-2-Clause, with the AOM patent license", "reading AVIF", "https://aomedia.googlesource.com/aom"),
    ("libc++, libunwind", "Apache-2.0 WITH LLVM-exception", "what the C++ libraries need, from llvm-mingw", "https://github.com/mstorsjo/llvm-mingw"),
    ("winpthreads", "MIT", "what the C++ libraries need, from llvm-mingw", "https://www.mingw-w64.org"),
    ("mingw-w64 runtime", "its own, much like BSD, and others for parts", "how a program starts on Windows, from llvm-mingw", "https://www.mingw-w64.org"),
    ("Roboto Flex", "OFL-1.1", "interface font", "https://github.com/googlefonts/roboto-flex"),
    ("Dancing Script", "OFL-1.1", "font for typed signatures", "https://github.com/googlefonts/DancingScript"),
    ("Lucide", "ISC, and MIT for those from Feather", "icons in the bars, some changed", "https://lucide.dev"),
    ("Tabler Icons", "MIT", "two icons in the bars, one changed", "https://tabler.io/icons"),
    ("Material Symbols Rounded", "Apache-2.0", "icons in menus", "https://github.com/google/material-design-icons"),
    ("scramble-ui", "MIT OR Apache-2.0", "the interface library, with changes", "https://github.com/scrambletools/scramble-ui"),
    ("iced_graphics, iced_widget", "MIT", "with changes; see the interface library's vendor/PATCHES.md", "https://github.com/iced-rs/iced"),
    ("iced_tiny_skia, iced_wgpu, iced_winit", "MIT", "with changes; see vendor/PATCHES.md", "https://github.com/iced-rs/iced"),
    ("wgpu-hal", "MIT OR Apache-2.0", "with changes; see vendor/PATCHES.md", "https://github.com/gfx-rs/wgpu"),
    ("winit", "Apache-2.0", "with changes; see vendor/PATCHES.md", "https://github.com/rust-windowing/winit"),
]


def dependencies():
    """Every package Cove.exe is built from, but Cove's own."""
    metadata = json.loads(
        subprocess.check_output(
            ["cargo", "metadata", "--format-version", "1", "--locked",
             "--filter-platform", "x86_64-pc-windows-gnullvm",
             "--features", "prev/public-updates,prev/mac-icons"],
            cwd=ROOT,
        )
    )
    packages = {package["id"]: package for package in metadata["packages"]}
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    root = next(id for id, package in packages.items() if package["name"] == "prev")
    seen, stack = set(), [root]
    while stack:
        id = stack.pop()
        if id in seen:
            continue
        seen.add(id)
        for dep in nodes[id]["deps"]:
            # Build scripts and normal dependencies end up in the binary or
            # shape it; development dependencies do not.
            if any(kind["kind"] in (None, "build") for kind in dep["dep_kinds"]):
                stack.append(dep["pkg"])
    own = set(metadata["workspace_members"])
    return sorted(
        (packages[id] for id in seen if id not in own),
        key=lambda package: (package["name"], package["version"]),
    )


def words(text):
    """What two copies of a license have in common, however they are laid out."""
    return re.sub(r"\W+", " ", text).strip().lower()


def texts(crates):
    """Each text once, under the names of all that come with it."""
    heif = Path(os.environ["COVE_HEIF_DIR"]) / "licences"
    files = FILES | {
        "libheif": [heif / "libheif.txt"],
        "libde265": [heif / "libde265.txt"],
        "kvazaar": [heif / "kvazaar.txt"],
        "libaom": [heif / "aom.txt", heif / "aom-patents.txt"],
    }
    of, without = {}, []
    for name, paths in files.items():
        for path in paths:
            text = path.read_text("utf-8", "replace")
            of.setdefault(words(text), (text, []))[1].append(name)
    for package in crates:
        name, folder = f'{package["name"]} {package["version"]}', Path(package["manifest_path"]).parent
        found = sorted(
            path for path in folder.iterdir()
            if path.is_file() and re.match(r"(?i)(un)?licen[cs]e|copying|copyright|notice", path.name)
        )
        for path in found:
            text = path.read_text("utf-8", "replace")
            of.setdefault(words(text), (text, []))[1].append(name)
        if not found and name not in files:
            by = ", ".join(package.get("authors") or []) or package.get("repository") or "its authors"
            without.append(f'{name}: {package.get("license")}, by {re.sub(r" *<[^>]*>", "", by)}')
    head = (
        "Cove is free software under the GNU Affero General Public License, version 3 or\n"
        "later. Its source is at https://github.com/AOE-234/cove. It is built from the\n"
        "works named below, each under the license that follows its name.\n"
    )
    parts = [head]
    if without:
        parts.append(
            "These come without a copy of their license. They name it, and it is among those\n"
            "below:\n\n" + "\n".join(without) + "\n"
        )
    for text, names in sorted(of.values(), key=lambda item: item[1][0].lower()):
        parts.append(", ".join(dict.fromkeys(names)) + "\n\n" + text.strip().replace("\r\n", "\n") + "\n")
    return ("\n" + "=" * 80 + "\n\n").join(parts)


def main():
    crates = dependencies()
    by_license = defaultdict(list)
    for package in crates:
        license = package.get("license") or "see the crate"
        by_license[license].append(f'{package["name"]} {package["version"]}')
    lines = [
        "# Third-party components",
        "",
        "Cove is licensed under the GNU Affero General Public License, version 3",
        "or later (see LICENSE). It is built from the components below, each",
        "under its own license. This file is generated by",
        "`scripts/third-party.py`.",
        "",
        "## Bundled libraries and fonts",
        "",
        "| Component | License | Use |",
        "|---|---|---|",
    ]
    for name, license, use, url in BUNDLED:
        lines.append(f"| [{name}]({url}) | {license} | {use} |")
    lines += [
        "",
        "The LGPL lets a program have a library built in when anyone can build it",
        "again with a changed copy. All of Cove's source is open under the AGPL, and",
        "`packaging/windows/build-heif.zsh` builds these from their own, so they can.",
        "HEIC is covered by patents in some countries, whoever wrote the reader.",
        "",
        f"## Rust crates ({len(crates)})",
        "",
        "Grouped by license, as each crate declares it.",
        "",
    ]
    for license in sorted(by_license, key=lambda license: (-len(by_license[license]), license)):
        lines.append(f"### {license}")
        lines.append("")
        lines.append(", ".join(by_license[license]))
        lines.append("")
    OUTPUT.write_text("\n".join(lines))
    TEXTS.write_text(texts(crates), "utf-8", newline="\n")
    print(f"wrote {OUTPUT.relative_to(ROOT)} and {TEXTS.relative_to(ROOT)}: {len(crates)} crates")


if __name__ == "__main__":
    main()
