# mupdf

What Cove uses of [MuPDF](https://mupdf.com), in Rust. `mupdf-sys` beside it
builds MuPDF 1.27.2 and holds its C.

It began as [mupdf-rs](https://github.com/messense/mupdf-rs) 0.8.0. What Cove
never calls is gone, and `vendor/PATCHES.md` tells what was changed.

Cove's copy of MuPDF and its bundled FreeType, Gumbo, HarfBuzz, jbig2dec,
Little CMS, libjpeg, OpenJPEG and zlib sources is modified for macOS.
The build omits other platforms and unused codecs and tools. Format support
such as WinAnsi text in PDFs, BMP headers and OpenType metrics is still
needed to read documents on the Mac.
