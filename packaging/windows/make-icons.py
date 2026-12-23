# /// script
# requires-python = ">=3.11"
# dependencies = ["numpy==2.3.5", "pillow==13.0.0", "resvg-py==0.5.0"]
# ///
"""Draw the icons of Cove's bars and menus as the masks the program holds.

    uv run packaging/windows/make-icons.py [--check]

Each line of `asked.txt` is an icon as the code asks for it, then its mask's
width and height, the pixels before its ink from the left and the top, the
pixels to one step of the drawing's 24, and how many such steps its lines are
wide. The drawings are in `reading_icons/drawings`. `--check` only compares.
"""

import io
import sys
from pathlib import Path

import numpy as np
import resvg_py
from PIL import Image

UI = Path(__file__).resolve().parents[2] / "crates/prev-chrome/src/ui"
ICONS = UI / "reading_icons"
FINE = 8  # Drawn this many times larger, for soft edges.


def mask(name: str, places: list[str]) -> bytes:
    width, height, left, top = map(int, places[:4])
    unit, line = map(float, places[4:])
    drawing = (ICONS / "drawings" / f"{name}.svg").read_text()
    drawing = drawing.replace('stroke-width="1.6"', f'stroke-width="{line}"', 1)
    side = round(24 * unit * FINE)
    drawn = resvg_py.svg_to_bytes(svg_string=drawing, width=side, height=side)
    alpha = np.asarray(Image.open(io.BytesIO(bytes(drawn))).convert("RGBA"))[..., 3]
    ys, xs = np.where(alpha > 20)
    ink = alpha[ys.min() : ys.max() + 1, xs.min() : xs.max() + 1]
    canvas = np.zeros((height * FINE, width * FINE), np.uint8)
    canvas[top * FINE :, left * FINE :][: ink.shape[0], : ink.shape[1]] = ink
    small = canvas.reshape(height, FINE, width, FINE).mean((1, 3)).round()
    return bytes([width, height]) + small.astype(np.uint8).tobytes()


def main() -> None:
    made = b""
    for asked in (UI / "reading/symbols/asked.txt").read_text().splitlines():
        key, places = asked.split(" = ")
        made += key.encode() + b"\n" + mask(key.split()[1], places.split())
    file = ICONS / "icons.bin"
    if "--check" not in sys.argv:
        file.write_bytes(made)
    elif file.read_bytes() != made:
        sys.exit("icons.bin is not what the drawings make")


if __name__ == "__main__":
    main()
