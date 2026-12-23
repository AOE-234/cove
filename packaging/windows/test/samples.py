# /// script
# requires-python = ">=3.12"
# dependencies = ["numpy==2.3.5", "pidng==4.0.9", "pillow==13.0.0", "reportlab==4.4.5"]
# ///
"""Makes the documents and photos `drive.py` uses, on a Mac. Nothing in them is real.

    uv run packaging/windows/test/samples.py OUT
"""

import itertools
import math
import random
import shutil
import subprocess
import sys
from pathlib import Path

import numpy
from pidng.core import RAW2DNG, DNGTags, Tag
from pidng.defs import (
    CalibrationIlluminant,
    CFAPattern,
    DNGVersion,
    Orientation,
    PhotometricInterpretation,
    PreviewColorSpace,
)
from PIL import Image, ImageDraw, ImageFilter, ImageFont
from reportlab.lib.colors import Color
from reportlab.lib.pagesizes import letter
from reportlab.pdfgen import canvas

CORAL = Path(__file__).resolve().parents[3] / "crates/prev-app/tests/common/corpus_tests/coral.heic"
WORDS = ["tide", "current", "harbor", "chart", "sounding", "depth", "channel", "buoy", "lantern", "signal", "vessel", "cargo", "measure", "sample", "column", "estimate", "average", "response", "figure", "table", "source", "margin"]


def pdf(path: Path, pages: int, title: str) -> None:
    random.seed(title)
    page = canvas.Canvas(str(path), pagesize=letter)
    _width, height = letter
    for number in range(1, pages + 1):
        page.setFont("Helvetica-Bold", 20)
        page.drawString(72, height - 80, f"{title}, page {number}")
        page.setFont("Helvetica", 11)
        y = height - 120
        while y > 220:
            line = " ".join(random.choice(WORDS) for _ in range(13))
            page.drawString(72, y, line.capitalize() + ".")
            y -= 16
        page.setStrokeColorRGB(0.85, 0.35, 0.3)
        points = [(72 + i * 4, 140 + 40 * math.sin(i / 7 + number)) for i in range(116)]
        for a, b in itertools.pairwise(points):
            page.line(*a, *b)
        if number == 1:
            # A colour of its own, so that the runs can find it on the screen.
            green = Color(0.6, 1, 0.7)
            page.acroForm.textfield(name="grade", x=430, y=height - 90, width=110, height=22, tooltip="Grade", fillColor=green)
        page.showPage()
    page.save()


def fonts(path: Path) -> None:
    """A page whose fonts are named but not in the file, as many programs leave them."""
    names = ["ArialMT", "Arial-BoldMT", "TimesNewRomanPSMT", "Calibri", "Georgia", "Verdana-Bold", "CourierNewPSMT", "NoSuchFont-Regular"]
    made = [f"<< /Type /Font /Subtype /TrueType /BaseFont /{name} /Encoding /WinAnsiEncoding >>" for name in names]
    asian = [
        ("STSong-Light", "GB1", "UniGB-UCS2-H", "潮汐表 测量", 6),
        ("STHeiti-Regular", "GB1", "UniGB-UCS2-H", "潮汐表 测量", 4),
        ("MHei-Medium", "CNS1", "UniCNS-UCS2-H", "潮汐表 測量", 4),
        ("KozGoPr6N-Regular", "Japan1", "UniJIS-UCS2-H", "潮の表 こんにちは", 4),
        ("KozMinPr6N-Regular", "Japan1", "UniJIS-UCS2-H", "潮の表 こんにちは", 6),
        ("HYGoThic-Medium", "Korea1", "UniKS-UCS2-H", "조수 표 안녕", 4),
    ]
    for name, letters, encoding, _words, flags in asian:
        about = f"<< /Type /FontDescriptor /FontName /{name} /Flags {flags} /ItalicAngle 0 /FontBBox [0 -200 1000 900] /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 >>"
        made.append(
            f"<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /{encoding} /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0 "
            f"/BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering ({letters}) /Supplement 1 >> /DW 1000 /FontDescriptor {about} >>] >>"
        )
    lines = [f"BT /F{n} 20 Tf 60 {740 - 30 * n} Td ({name}: Harbor chart 123) Tj ET" for n, name in enumerate(names)]
    for n, (_name, _letters, _encoding, words, _flags) in enumerate(asian, len(names)):
        lines.append(f"BT /F{n} 20 Tf 60 {740 - 30 * n} Td <{words.encode('utf-16-be').hex()}> Tj ET")
    text = "\n".join(lines).encode()
    used = " ".join(f"/F{n} {5 + n} 0 R" for n in range(len(made)))
    parts = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << {used} >> >> >>".encode(),
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(text), text),
        *(font.encode() for font in made),
    ]
    data, places = bytearray(b"%PDF-1.7\n"), []
    for number, part in enumerate(parts, 1):
        places.append(len(data))
        data += b"%d 0 obj\n%s\nendobj\n" % (number, part)
    table = len(data)
    data += b"xref\n0 %d\n0000000000 65535 f \n" % (len(parts) + 1)
    data += b"".join(b"%010d 00000 n \n" % place for place in places)
    data += b"trailer << /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(parts) + 1, table)
    path.write_bytes(data)


def scan(path: Path) -> None:
    """Two pages that are only pictures of text, the second scanned upside down."""
    sheets = []
    for number, turn in ((1, 0), (2, 180)):
        sheet = Image.new("RGB", (1275, 1650), (250, 248, 240))
        draw = ImageDraw.Draw(sheet)
        draw.text((120, 120), f"Photosynthesis Exam, sheet {number}", fill=(30, 30, 40), font=ImageFont.load_default(56))
        for line in range(18):
            words = " ".join(WORDS[(line * 5 + n) % len(WORDS)] for n in range(9))
            draw.text((120, 260 + line * 60), words, fill=(40, 40, 50), font=ImageFont.load_default(30))
        sheets.append(sheet.rotate(turn))
    sheets[0].save(path, save_all=True, append_images=sheets[1:], resolution=150)


def scene(width: int, height: int, label: str) -> Image.Image:
    """A harbor at dusk: smooth sky, hard edges, fine grain, and its kind written on it."""
    y, x = numpy.mgrid[0:height, 0:width].astype(numpy.float32)
    fx, fy = x / width, y / height
    sky = numpy.stack([90 + 150 * fy + 20 * fx, 120 + 60 * fy, 190 - 60 * fy + 20 * fx], -1)
    water = numpy.stack([30 + 60 * fx, 80 + 40 * numpy.sin(fy * 90 + fx * 8), 110 + 50 * numpy.sin(fy * 70)], -1)
    pixels = numpy.where((fy > 0.6)[..., None], water, sky)
    pixels += numpy.random.default_rng(8).normal(0, 3, pixels.shape)
    picture = Image.fromarray(numpy.clip(pixels, 0, 255).astype(numpy.uint8))
    draw = ImageDraw.Draw(picture)
    unit = height / 20
    draw.ellipse([width * 0.62, height * 0.18, width * 0.62 + 4 * unit, height * 0.18 + 4 * unit], fill=(255, 214, 150))
    draw.polygon([(width * 0.2, height * 0.62), (width * 0.45, height * 0.62), (width * 0.41, height * 0.7), (width * 0.24, height * 0.7)], fill=(150, 40, 30))
    draw.polygon([(width * 0.32, height * 0.3), (width * 0.32, height * 0.6), (width * 0.43, height * 0.6)], fill=(245, 240, 230))
    draw.text((unit, unit), label, fill=(255, 255, 255), font_size=int(unit * 1.6))
    return picture



def kinds(out: Path) -> None:
    """One photo of every other kind Cove opens."""
    out.mkdir()
    scene(1600, 1200, "AVIF").save(out / "Kind.avif", quality=70)
    scene(1600, 1200, "WebP").save(out / "Kind.webp", quality=85)
    scene(1600, 1200, "BMP").save(out / "Kind.bmp")
    pages = [scene(1000, 1300, f"TIFF, page {n}") for n in (1, 2, 3)]
    pages[0].save(out / "Kind.tiff", save_all=True, append_images=pages[1:], compression="tiff_lzw")
    frames = []
    for step in range(12):
        frame = scene(600, 450, "GIF").filter(ImageFilter.GaussianBlur(1))
        ImageDraw.Draw(frame).ellipse([40 + step * 42, 330, 90 + step * 42, 380], fill=(240, 90, 60))
        frames.append(frame)
    frames[0].save(out / "Kind.gif", save_all=True, append_images=frames[1:], duration=80, loop=0)

    # As an iPhone keeps them: 12 megapixels, Display P3, stored sideways.
    whole = out / "whole.png"
    scene(4032, 3024, "HEIC, 12 MP").save(whole)
    p3 = "/System/Library/ColorSync/Profiles/Display P3.icc"
    subprocess.run(["sips", "-m", p3, "-s", "format", "heic", "-s", "formatOptions", "80", str(whole), "--out", str(out / "Kind.heic")], check=True, capture_output=True)
    whole.unlink()

    # A camera's own numbers: one colour a pixel, in the Bayer pattern.
    raw = numpy.asarray(scene(2000, 1500, "RAW").convert("RGB")).astype(numpy.float32) / 255
    linear = numpy.where(raw <= 0.04045, raw / 12.92, ((raw + 0.055) / 1.055) ** 2.4)
    mosaic = numpy.empty(raw.shape[:2], numpy.float32)
    mosaic[0::2, 0::2] = linear[0::2, 0::2, 0]
    mosaic[0::2, 1::2] = linear[0::2, 1::2, 1]
    mosaic[1::2, 0::2] = linear[1::2, 0::2, 1]
    mosaic[1::2, 1::2] = linear[1::2, 1::2, 2]

    tags = DNGTags()
    tags.set(Tag.ImageWidth, mosaic.shape[1])
    tags.set(Tag.ImageLength, mosaic.shape[0])
    tags.set(Tag.TileWidth, mosaic.shape[1])
    tags.set(Tag.TileLength, mosaic.shape[0])
    tags.set(Tag.Orientation, Orientation.Horizontal)
    tags.set(Tag.PhotometricInterpretation, PhotometricInterpretation.Color_Filter_Array)
    tags.set(Tag.SamplesPerPixel, 1)
    tags.set(Tag.BitsPerSample, 16)
    tags.set(Tag.CFARepeatPatternDim, [2, 2])
    tags.set(Tag.CFAPattern, CFAPattern.RGGB)
    tags.set(Tag.BlackLevel, 512)
    tags.set(Tag.WhiteLevel, 16383)
    srgb = [[32405, 10000], [-15371, 10000], [-4985, 10000], [-9693, 10000], [18760, 10000], [416, 10000], [556, 10000], [-2040, 10000], [10572, 10000]]
    tags.set(Tag.ColorMatrix1, srgb)
    tags.set(Tag.CalibrationIlluminant1, CalibrationIlluminant.D65)
    tags.set(Tag.AsShotNeutral, [[1, 1], [1, 1], [1, 1]])
    tags.set(Tag.Make, "Harbor")
    tags.set(Tag.Model, "Test Camera")
    tags.set(Tag.DNGVersion, DNGVersion.V1_4)
    tags.set(Tag.DNGBackwardVersion, DNGVersion.V1_2)
    tags.set(Tag.PreviewColorSpace, PreviewColorSpace.sRGB)
    converter = RAW2DNG()
    converter.options(tags, path="", compress=False)
    converter.convert((mosaic * (16383 - 512) + 512).astype(numpy.uint16), filename=str(out / "Kind.dng"))


def main() -> None:
    samples = Path(sys.argv[1]) / "samples"
    (samples / "One").mkdir(parents=True, exist_ok=True)
    (samples / "Two").mkdir(parents=True, exist_ok=True)
    pdf(samples / "One" / "Lab Report.pdf", 40, "Lab Report")
    pdf(samples / "Two" / "Lab Report.pdf", 3, "Another Lab Report")
    pdf(samples / "One" / "Tide Tables.pdf", 12, "Tide Tables")
    fonts(samples / "One" / "Fonts.pdf")
    scan(samples / "One" / "Scan.pdf")
    notes = ["# Harbor notes", "", "A list of **things** to check.", ""]
    notes += [f"- Buoy {n}: {' '.join(random.choice(WORDS) for _ in range(12))}" for n in range(80)]
    notes += ["", "| Depth | Reading |", "|---|---|"] + [f"| {n} m | {n * 7 % 31} |" for n in range(30)]
    (samples / "One" / "Notes.md").write_text("\n".join(notes) + "\n", "utf-8")
    photo = Image.new("RGB", (4032, 3024))
    draw = ImageDraw.Draw(photo)
    for band in range(0, 3024, 24):
        draw.rectangle((0, band, 4032, band + 24), fill=(40 + band // 20, 120 + band // 40, 210 - band // 24))
    draw.ellipse((2700, 400, 3300, 1000), fill=(250, 214, 120))
    photo.save(samples / "One" / "Shore.jpg", quality=88)
    photo.resize((1200, 900)).save(samples / "One" / "Shore.png")
    (samples / "One" / "Mark.svg").write_text(
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><circle cx="32" cy="32" r="28" fill="#e2725b"/>'
        '<path d="M18 34l10 10 20-24" fill="none" stroke="#fff" stroke-width="6"/></svg>'
    )
    shutil.copyfile(CORAL, samples / "One" / "Coral.heic")
    kinds(samples / "Kinds")


main()
