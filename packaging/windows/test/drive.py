"""Installs Cove on this Windows machine as a person would, uses it, photographs it and removes it."""

import csv
import ctypes
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
import traceback
import winreg
from pathlib import Path

import desk
import psutil
import pypdf
from PIL import Image, ImageChops, ImageStat

IN, OUT = Path(sys.argv[1]), Path(sys.argv[2])
ONLY = sys.argv[3] if len(sys.argv) > 3 else ""
SHOTS = OUT / "pictures"
LOCAL = Path(os.environ["LOCALAPPDATA"])
PROGRAM = LOCAL / "Programs" / "Cove" / "Cove.exe"
LICENSES = PROGRAM.with_name("Licenses.txt")
# Another program to use in place of the installed one, to find out what it does.
USED = Path(os.environ.get("COVE_USED") or PROGRAM)
WORK = Path(os.environ["USERPROFILE"]) / "Documents" / "Samples"
ONE, TWO = WORK / "One", WORK / "Two"
OUT.mkdir(parents=True, exist_ok=True)
FIELD = (144, 241, 187)
LISTED = r"Software\Microsoft\Windows\CurrentVersion\Uninstall"
results: list[dict] = []
state: dict = {}
gone: list[str] = []


def step(name: str, always: bool = False):
    def wrap(run):
        if ONLY and not always and not any(part in name for part in ONLY.split("|")):
            return run
        began = time.time()
        with (OUT / "clock.txt").open("a", encoding="utf-8") as clock:
            clock.write(f"{time.time() * 1000 % 1e8:.0f} == {name}\n")
        try:
            said, good = run() or "", True
        except Exception as error:  # noqa: BLE001
            said, good = f"{type(error).__name__}: {error}\n{traceback.format_exc(limit=3)}", False
            try:
                desk.shot(SHOTS / f"FAILED {name.replace(':', ',')}.png")
            except OSError:
                pass
        results.append({"step": name, "ok": good, "seconds": round(time.time() - began, 2), "said": said})
        print(f"{'ok  ' if good else 'FAIL'} {name} ({results[-1]['seconds']} s) {said}", flush=True)
        return run

    return wrap


def registry(path: str, name: str = "") -> str:
    with winreg.OpenKey(winreg.HKEY_CURRENT_USER, path) as key:
        return winreg.QueryValueEx(key, name)[0]


def cove(*files: Path, program: Path = USED, env: dict | None = None) -> subprocess.Popen:
    state["started"] = number = state.get("started", 0) + 1
    said = (OUT / f"program {number:02}.txt").open("wb")
    return subprocess.Popen([str(program), *map(str, files)], stdout=said, stderr=said, env=dict(os.environ, **(env or {})))


def mine() -> list[int]:
    """Cove's own windows, front first."""
    return [x for x in desk.windows(state["app"].pid) if desk.title(x) and desk.rect(x)[2] - desk.rect(x)[0] > 300]


def main_window(seconds: float = 30.0) -> int:
    found = desk.wait(mine, seconds)
    if not found:
        code = state["app"].poll()
        raise AssertionError(f"no window after {seconds} s; the program {'runs' if code is None else f'ended with {code}'}")
    return found[0]


def start(*files: Path, **more) -> int:
    """Starts Cove when it does not run, and gives its window a usual place."""
    app = state.get("app")
    if app and app.poll() and app is not state.get("ended"):  # 0 is its last window closed
        gone.append(f"Cove had ended with {app.poll() & 0xFFFFFFFF:#x} before {[f.name for f in files]}")
    if app is None or app.poll() is not None:
        state["app"] = cove(*files, **more)
        window = main_window()
        desk.place(window, 160, 40, 1500, 960)
    else:
        assert cove(*files).wait(20) == 0
        window = main_window()
    desk.front(window)
    desk.settle(window)
    return window


def show(path: Path) -> int:
    """Opens `path` and waits until a window shows it."""
    app = state.get("app")
    same = app is not None and app.poll() is None and any(path.stem in desk.title(x) for x in mine())
    start(path)
    if same:  # Its namesake in another folder may be what shows until then.
        time.sleep(1.5)
    found = desk.wait(lambda: next((x for x in mine() if path.stem in desk.title(x)), None), 20)
    assert found, f"{path.name} did not open: {[desk.title(x) for x in mine()]}"
    desk.front(found)
    desk.settle(found)
    return found


def quit_app() -> int:
    if "app" not in state:
        return 0
    app = state["ended"] = state["app"]
    if app.poll() is None:
        desk.front(main_window())
        desk.keys("esc")
        desk.keys("ctrl+q")
    try:
        return app.wait(30)
    except subprocess.TimeoutExpired:
        app.kill()
        raise


def middle(window: int) -> tuple[float, float]:
    left, top, right, bottom = desk.rect(window)
    return (left + right) / 2, (top + bottom) / 2


def subtypes(path: Path) -> list[str]:
    """The kinds of marks a PDF holds, read by another program's library."""
    pages = pypdf.PdfReader(str(path)).pages
    return [str(mark.get_object()["/Subtype"]) for page in pages for mark in page.get("/Annots") or []]


def grade(path: Path) -> str:
    fields = pypdf.PdfReader(str(path)).get_fields() or {}
    return str(fields["grade"].value or "")


def page_top(window: int) -> None:
    """A file opens where it was last read, and as large."""
    desk.keys("ctrl+home")
    desk.keys("ctrl+alt+9")
    desk.settle(window)


def name_file(path: Path) -> None:
    """Pasted, since Windows' own box loses letters typed while it looks for names that fit."""
    subprocess.run(["powershell", "-NoProfile", "-Command", f"Set-Clipboard -Value '{path}'"], check=True, timeout=60)
    desk.keys("ctrl+a")
    desk.keys("ctrl+v")
    time.sleep(0.5)
    desk.keys("enter")


def type_grade(window: int, text: str, part: tuple[float, float] = (0, 1)) -> None:
    at = desk.wait(lambda: desk.find(window, FIELD, part), 10)
    assert at, "the grade's field is not on the screen"
    desk.click(*at)
    time.sleep(0.4)
    desk.keys("ctrl+a")
    desk.write(text)


@step("The machine", always=True)
def _():
    size = desk.set_resolution(1920, 1080)
    shutil.copytree(IN / "samples", WORK, dirs_exist_ok=True)
    # A server has them off; the machines people buy have them on.
    before = desk.animations(True)
    import winreg

    with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") as key:
        kind = winreg.QueryValueEx(key, "ProcessorNameString")[0].strip()
    return f"{sys.getwindowsversion()}, screen {size}, {os.cpu_count()} processors of {kind}; animations were {'on' if before else 'off'}, now on"


@step("Install", always=True)
def _():
    setup = IN / "Cove Setup.exe"
    shutil.copyfile(IN / "Cove.Setup.exe", setup)
    done = subprocess.run([str(setup), "--install"], capture_output=True, text=True, timeout=60, check=False)
    assert done.returncode == 0, f"{done.returncode} {done.stdout} {done.stderr}"
    assert PROGRAM.is_file(), f"{PROGRAM} is missing"
    licenses = LICENSES.read_text("utf-8")
    assert "MuPDF" in licenses and "Lucide" in licenses, "the licenses are not beside the program"
    link = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/Cove.lnk"
    assert link.is_file(), "no Start menu shortcut"
    entry = registry(LISTED + r"\AOE234.Cove", "DisplayName")
    return f"{PROGRAM} {PROGRAM.stat().st_size} bytes, uninstall entry {entry!r}"


@step("Start with nothing open")
def _():
    began = time.time()
    state["app"] = cove()
    window = main_window()
    shown = time.time() - began
    desk.place(window, 160, 40, 1500, 960)
    desk.settle(window)
    desk.shot(SHOTS / "01 Start.png")
    return f"window after {shown:.2f} s, class {desk.kind(window)}, title {desk.title(window)!r}"


@step("Open every kind of file")
def _():
    said = []
    names = ["Lab Report.pdf", "Notes.md", "Shore.jpg", "Shore.png", "Coral.heic", "Mark.svg", "Tide Tables.pdf"]
    for number, name in enumerate(names, 2):
        began = time.time()
        window = show(ONE / name)
        if number == 2:
            desk.place(window, 160, 40, 1500, 960)
            desk.settle(window)
        desk.shot(SHOTS / f"{number:02} {name}.png")
        said.append(f"{name} {time.time() - began:.1f} s {desk.rect(window)}")
    return "; ".join(said)


@step("Scroll with the wheel")
def _():
    window = show(ONE / "Lab Report.pdf")
    left, top, right, bottom = desk.rect(window)
    before = desk.settle(window)
    desk.move((left + right) / 2, (top + bottom) / 2)
    desk.wheel(-120)
    one = desk.settle(window)
    assert before.tobytes() != one.tobytes(), "the page did not move"
    desk.shot(SHOTS / "10 One notch.png")
    busy = desk.cpu(state["app"].pid)
    began = time.time()
    desk.wheel(-120, 40, 0.06)
    desk.wheel(120, 40, 0.06)
    seconds = time.time() - began
    busy = desk.cpu(state["app"].pid) - busy
    desk.settle(window)
    return f"{seconds:.1f} s of turning the wheel took {busy:.1f} s of processor time"


@step("Frames while scrolling")
def _():
    """Cove's own record of when it handed each picture to Windows."""
    window = show(ONE / "Lab Report.pdf")
    left, top, right, bottom = desk.rect(window)
    desk.move((left + right) / 2, (top + bottom) / 2)
    for turn in (-120, 120, -120, 120):
        desk.wheel(turn, 25, 0.03)
        time.sleep(0.4)
    time.sleep(3)
    logs = [f for name in ("LOCALAPPDATA", "APPDATA") for f in Path(os.environ[name]).rglob("scroll-frames*.csv")]
    assert logs, "there is no record of frames"
    shutil.copy(logs[0], OUT / "scroll-frames.csv")
    rows = csv.DictReader(line for line in logs[0].read_text("utf-8").splitlines() if not line.startswith("#"))
    gaps, drawing, long = [], [], []
    for row in rows:
        ended, before = int(row["submit_return_us"] or 0), int(row["previous_submit_us"] or 0)
        if int(row["seq"] or 0) and before and ended - before >= 250_000:
            long.append(f"{(ended - before) / 1000:.0f}")
        elif int(row["seq"] or 0) and before and ended > before:
            gaps.append((ended - before) / 1000)
            drawing.append((int(row["draw_end_us"]) - int(row["draw_start_us"])) / 1000)
    assert len(gaps) > 30, f"only {len(gaps)} frames were timed"
    began, threads = time.time(), desk.threads(state["app"].pid)
    for turn in (-120, 120):
        desk.wheel(turn, 40, 0.06)
    after, seconds = desk.threads(state["app"].pid), time.time() - began
    busy = sorted(((used - threads.get(key, 0.0), key[1]) for key, used in after.items()), reverse=True)
    work = ", ".join(f"{name or 'unnamed'} {used:.2f}" for used, name in busy[:8] if used > 0.01)
    middle, slow = statistics.median(gaps), sorted(gaps)[int(len(gaps) * 0.95)]
    return (
        f"{len(gaps)} pictures; between two: middle {middle:.1f} ms, slowest twentieth over {slow:.1f} ms; "
        f"not counted there, {len(long)} of a quarter of a second or more ({', '.join(long) or 'none'} ms), some of them rests between turns; "
        f"Cove's own drawing: middle {statistics.median(drawing):.1f} ms; "
        f"processor seconds by thread in {seconds:.1f} s of turning the wheel: {work}"
    )


@step("At rest")
def _():
    window = show(ONE / "Lab Report.pdf")
    left, _top, right, bottom = desk.rect(window)
    desk.move((left + right) / 2, bottom - 8)
    time.sleep(3)
    busy = desk.cpu(state["app"].pid)
    time.sleep(5)
    busy = desk.cpu(state["app"].pid) - busy
    assert busy < 0.25, f"{busy:.2f} s of processor time in 5 s of rest"
    return f"{busy * 1000:.0f} ms of processor time in 5 s, {desk.memory(state['app'].pid) >> 20} MB of its own memory, in pieces {desk.regions(state['app'].pid)}"


@step("What a picture costs")
def _():
    if USED == PROGRAM:
        return "not tried: the installed program does not measure it"
    quit_app()
    window = start(ONE / "Lab Report.pdf", env={"COVE_DRAW_BENCH": "1"})
    time.sleep(6)
    desk.move(*middle(window))
    desk.wheel(-120)
    time.sleep(30)
    said = (OUT / f"program {state['started']:02}.txt").read_text("utf-8", "replace")
    quit_app()
    return "\n".join(line for line in said.splitlines() if line.startswith("cost"))


@step("The menu")
def _():
    window = show(ONE / "Lab Report.pdf")
    pid, said = state["app"].pid, []
    for keys, opens in (("alt", True), ("f10", True), ("ctrl+alt+1", False), ("alt+right", False)):
        desk.keys(keys)
        found = desk.wait(lambda: desk.menu(pid), 1.5)
        if keys == "alt":
            time.sleep(0.5)
            desk.shot(SHOTS / "11 Alt.png")
        while desk.menu(pid):
            desk.keys("esc")
            time.sleep(0.3)
        assert bool(found) == opens, f"{keys} {'opened no' if opens else 'opened the'} menu"
        said.append(f"{keys} {'opens it' if opens else 'does not'}")
    left, top, _right, _bottom = desk.rect(window)
    desk.click(left + 24, top + 24)
    time.sleep(0.8)
    desk.shot(SHOTS / "12 Menu.png")
    assert desk.menu(pid), "the button opened no menu"
    desk.keys("esc")
    return ", ".join(said) + ", the button opens it"


def differs(a: Image.Image, b: Image.Image) -> int:
    """How many points are not the same."""
    return sum(ImageChops.difference(a.convert("L"), b.convert("L")).point(lambda v: 255 * (v > 24)).histogram()[255:])


@step("Settings")
def _():
    window = show(ONE / "Lab Report.pdf")
    before = desk.settle(window)
    desk.keys("ctrl+comma")
    began = time.time()
    assert desk.wait(lambda: differs(before, desk.shot(SHOTS / "13 Settings.png", window)) > 100_000, 10), "nothing came"
    took = time.time() - began
    desk.settle(window)
    desk.shot(SHOTS / "13 Settings.png")
    desk.keys("esc")
    return f"there after {took:.1f} s"


@step("Right-click a word")
def _():
    window = show(ONE / "Lab Report.pdf")
    left, top, right, bottom = desk.rect(window)
    desk.click((left + right) / 2, top + (bottom - top) * 0.45, right=True)
    desk.settle(window)
    desk.shot(SHOTS / "14 Right click.png")
    desk.keys("esc")


def clipboard() -> str:
    read = ["powershell", "-NoProfile", "-Command", "Get-Clipboard -Raw"]
    return subprocess.run(read, capture_output=True, text=True, check=False).stdout


@step("Copy text to other programs")
def _():
    window = show(ONE / "Lab Report.pdf")
    x, y = middle(window)
    desk.click(x, y)
    desk.keys("ctrl+a")
    desk.keys("ctrl+c")
    time.sleep(1)
    page = clipboard()
    assert "Lab Report" in page, f"after Select All in a PDF the clipboard holds {page[:200]!r}"
    window = show(ONE / "Notes.md")
    left, top, right, _bottom = desk.rect(window)
    # A choice of words begins on the words and stays within one paragraph or
    # point, so try a line at a time.
    for down in range(180, 420, 14):
        desk.drag((left + 440, top + down), (right - 480, top + down), 20)
        desk.keys("ctrl+c")
        time.sleep(0.5)
        notes = clipboard()
        if notes != page:
            break
    desk.shot(SHOTS / "14 Chosen words.png")
    assert len(notes) > 10 and notes != page, f"after choosing words in Markdown it holds {notes[:200]!r}"
    return f"{len(page)} letters of the PDF; from the Markdown {notes[:80]!r}"


@step("Find a word")
def _():
    window = show(ONE / "Lab Report.pdf")
    desk.keys("ctrl+f")
    time.sleep(0.4)
    desk.write("lantern")
    time.sleep(1.5)
    desk.settle(window)
    desk.shot(SHOTS / "31 Find.png")
    desk.keys("esc")


@step("Fonts a document names but does not hold")
def _():
    began = time.time()
    window = show(ONE / "Fonts.pdf")
    took = time.time() - began
    desk.shot(SHOTS / "32 Fonts.png")
    desk.move(*middle(window))
    desk.wheel(-120, 6)
    desk.settle(window)
    desk.shot(SHOTS / "32 Fonts, further down.png")
    assert took < 6, f"{took:.1f} s to open"
    return f"open and still after {took:.1f} s {desk.rect(window)}"


@step("Draw with the pen")
def _():
    path = ONE / "Tide Tables.pdf"
    window = show(path)
    x, y = middle(window)
    desk.click(x, y)
    desk.keys("p")
    time.sleep(0.8)
    desk.drag((x - 200, y), (x + 200, y + 120), 40)
    desk.settle(window)
    desk.shot(SHOTS / "33 Pen.png")
    desk.keys("ctrl+s")
    found = desk.wait(lambda: "/Ink" in subtypes(path), 15, 0.3)
    desk.keys("esc")
    desk.keys("v")
    assert found, f"the file holds {subtypes(path)}"
    return f"the file holds {subtypes(path)}"


def scrolled(before: Image.Image, after: Image.Image) -> int:
    """How many points further down the file the window shows `after` than `before`."""
    width, height = before.size
    page = (width // 5, 100, width * 4 // 5, height - 40)
    a, b = (i.convert("L").crop(page).resize((width // 10, height - 140)) for i in (before, after))

    def unlike(by: int) -> float:
        shared = a.height - by
        return ImageStat.Stat(ImageChops.difference(a.crop((0, by, a.width, a.height)), b.crop((0, 0, b.width, shared)))).mean[0]

    return min(range(a.height - 100), key=unlike)


@step("A finger on the screen")
def _():
    """What a person with a touch screen does. Each part is tried, whatever the others did."""
    window = show(ONE / "Tide Tables.pdf")
    window = show(ONE / "Lab Report.pdf")
    left, top, right, _ = desk.rect(window)
    x, y = middle(window)
    failed, said = [], []

    def moved(name: str, number: int, act) -> None:
        before = desk.settle(window)
        act()
        time.sleep(0.4)
        after = desk.settle(window)
        desk.shot(SHOTS / f"58 Finger {number}, {name}.png", window)
        changed = differs(before, after)
        said.append(f"{name}: {changed} points changed")
        if changed < 2000:
            failed.append(name)

    moved("a finger slid up", 1, lambda: desk.slide([(x, y + 200)], [(x, y - 200)]))
    before = desk.settle(window)
    desk.slide([(x, y + 100)], [(x, y - 50)], 0.15, stop=False)
    time.sleep(1.2)
    desk.settle(window)
    far = scrolled(before, desk.shot(SHOTS / "58 Finger 1, after a flick.png", window))
    said.append(f"a flick of 150 points took the page {far} along")
    if far < 200:
        failed.append("a flick")
    moved("two fingers apart", 2, lambda: desk.slide([(x - 60, y), (x + 60, y)], [(x - 260, y), (x + 260, y)]))
    moved("two fingers together", 3, lambda: desk.slide([(x - 260, y), (x + 260, y)], [(x - 60, y), (x + 60, y)]))
    moved("held on a word", 4, lambda: desk.tap(x, y, hold=1.2))
    desk.keys("esc")
    shown = desk.title(window)
    for part in (0.25, 0.75):
        desk.tap(left + (right - left) * part, top + 72)
        time.sleep(0.8)
        if desk.title(window) != shown:
            break
    said.append(f"tapped the other tab: {shown!r}, then {desk.title(window)!r}")
    if desk.title(window) == shown:
        failed.append("tapped the other tab")
    desk.shot(SHOTS / "58 Finger 5, the other tab.png", window)
    assert not failed, f"nothing came of: {failed}; {said}"
    return "; ".join(said)


@step("A pen on the screen")
def _():
    path = ONE / "Tide Tables.pdf"
    window = show(path)
    x, y = middle(window)
    before = subtypes(path).count("/Ink")
    desk.click(x, y - 60)
    desk.keys("p")
    time.sleep(0.8)
    desk.slide([(x - 220, y + 60)], [(x + 180, y + 180)], 0.6, desk.PEN)
    time.sleep(0.3)
    desk.slide([(x - 220, y + 160)], [(x + 180, y + 280)], 0.6)
    desk.settle(window)
    desk.shot(SHOTS / "59 Pen on the screen.png", window)
    desk.keys("ctrl+s")
    found = desk.wait(lambda: subtypes(path).count("/Ink") >= before + 2, 15, 0.3)
    desk.keys("esc")
    desk.keys("v")
    assert found, f"the file holds {subtypes(path)}, {before} drawn before"
    return "a stroke of a pen and one of a finger are in the file"


@step("A text box with odd characters")
def _():
    path = ONE / "Tide Tables.pdf"
    window = show(path)
    x, y = middle(window)
    desk.keys("t")
    time.sleep(0.8)
    desk.click(x - 100, y - 120)
    time.sleep(0.6)
    began = time.time()
    desk.write("✓ Good work 95⁄100 — 很好")
    desk.settle(window)
    desk.shot(SHOTS / "34 Text box.png")
    desk.keys("ctrl+s")
    found = desk.wait(lambda: "/FreeText" in subtypes(path), 20, 0.3)
    took = time.time() - began
    desk.keys("esc")
    desk.keys("esc")
    desk.keys("v")
    assert found, f"the file holds {subtypes(path)}"
    return f"saved {took:.1f} s after the first letter"


@step("Edit Markdown")
def _():
    path = ONE / "Notes.md"
    window = show(path)
    desk.keys("ctrl+alt+e")
    desk.settle(window)
    x, y = middle(window)
    desk.click(x, y)
    desk.keys("ctrl+home")
    desk.write("Checked by hand. ")
    desk.settle(window)
    desk.shot(SHOTS / "35 Editing.png")
    desk.keys("ctrl+s")
    found = desk.wait(lambda: "Checked by hand." in path.read_text("utf-8"), 15, 0.3)
    desk.keys("ctrl+alt+e")
    assert found, path.read_text("utf-8")[:120]
    return repr(path.read_text("utf-8")[:60])


@step("Turn a photo")
def _():

    path = ONE / "Shore.png"
    window = show(path)
    desk.keys("ctrl+r")
    desk.settle(window)
    desk.keys("ctrl+s")
    size = lambda: Image.open(path).size
    found = desk.wait(lambda: size() == (900, 1200), 15, 0.3)
    desk.shot(SHOTS / "36 Turned.png")
    assert found, f"the file is {size()}"
    return f"the file is {size()}"


@step("Folder Bar and sidebar")
def _():
    window = show(ONE / "Lab Report.pdf")
    left, _top, right, bottom = desk.rect(window)
    desk.move((left + right) / 2, bottom - 60)
    desk.move((left + right) / 2, bottom - 8)
    time.sleep(1.5)
    desk.shot(SHOTS / "37 Folder Bar.png")
    desk.move((left + right) / 2, bottom - 300)
    desk.keys("ctrl+alt+2")
    time.sleep(1)
    desk.settle(window)
    desk.shot(SHOTS / "38 Thumbnails.png")
    desk.keys("ctrl+alt+1")


@step("Split View")
def _():
    one, two = WORK / "Side" / "First.pdf", WORK / "Side" / "Second.pdf"
    one.parent.mkdir(exist_ok=True)
    shutil.copy(ONE / "Tide Tables.pdf", one)
    shutil.copy(TWO / "Lab Report.pdf", two)
    before = one.read_bytes()
    window = show(one)
    desk.keys("ctrl+backslash")
    time.sleep(1)
    desk.settle(window)
    left, top, right, bottom = desk.rect(window)
    x, y = left + (right - left) * 0.75, top + (bottom - top) * 0.512
    desk.click(x, y)
    time.sleep(1)
    desk.shot(SHOTS / "39 Split View, what to put there.png")
    # "Open File…" is the menu's first line; how high the menu begins goes by how many files it lists.
    menu = min(y for _, y in desk.spots(window, (255, 255, 255), (0.5, 1)) if y > top + 100)
    desk.click(x - 95, menu + 20)
    time.sleep(2.5)
    name_file(two)
    time.sleep(2)
    desk.settle(window)
    # The first click on the other side only chooses it, so an armed pen cannot mark the wrong page.
    desk.click(left + (right - left) * 0.75, bottom - 60)
    desk.settle(window)
    type_grade(window, "A 95", (0.5, 1))
    time.sleep(0.5)
    desk.shot(SHOTS / "39 Split View.png")
    held = desk.wait(lambda: grade(two) == "A 95", 15, 0.3)
    desk.keys("esc")
    desk.keys("ctrl+backslash")
    desk.settle(window)
    assert held, f"the file on the right holds {grade(two)!r}"
    assert one.read_bytes() == before, "the file on the left changed"
    return "a grade typed on the right went into that file only"


@step("Share, more and the choice of a file")
def _():
    window = show(ONE / "Lab Report.pdf")
    _left, top, right, _bottom = desk.rect(window)
    desk.click(right - 179, top + 26)
    desk.settle(window)
    desk.shot(SHOTS / "40 More.png")
    desk.keys("esc")
    desk.click(right - 216, top + 26)
    time.sleep(2)
    desk.shot(SHOTS / "41 Share.png")
    desk.keys("esc")
    desk.front(window)
    desk.keys("ctrl+o")
    time.sleep(2.5)
    desk.shot(SHOTS / "42 Open.png")
    desk.keys("esc")
    time.sleep(0.5)
    desk.front(window)
    desk.keys("ctrl+shift+s")
    time.sleep(1.5)
    desk.shot(SHOTS / "43 Export.png")
    desk.keys("esc")


@step("Words in a scan")
def _():
    window = show(ONE / "Scan.pdf")
    time.sleep(4)
    desk.keys("ctrl+f")
    time.sleep(0.4)
    desk.write("photosynthesis")
    time.sleep(4)
    left, top, right, bottom = desk.rect(window)

    def page() -> bytes:
        return desk.settle(window).crop((0, 80, right - left, bottom - top)).tobytes()

    first = page()
    desk.shot(SHOTS / "44 Scan.png")
    desk.keys("enter")
    time.sleep(1.5)
    second = page()
    desk.shot(SHOTS / "44 Scan, the next find.png")
    desk.keys("enter")
    time.sleep(1.5)
    third = page()
    desk.keys("esc")
    assert first != second, "only one of the two sheets was found"
    assert third != second, "a third press stayed on the second sheet"
    return "found on both sheets, the second of them upside down"


@step("A dense screen")
def _():
    window = show(ONE / "Lab Report.pdf")
    plain = desk.shape(window, FIELD)
    before = desk.density(2)
    time.sleep(2)
    desk.place(window, 60, 20, 1800, 1000)
    began = time.time()
    right = desk.wait(lambda: abs(desk.shape(window, FIELD) / plain - 1) < 0.04, 5, 0.05)
    took, shape = time.time() - began, desk.shape(window, FIELD)
    desk.settle(window)
    desk.shot(SHOTS / "45 Dense.png")
    dense = desk.dots(window)
    desk.keys("alt")
    time.sleep(1)
    desk.shot(SHOTS / "45 Dense, the menu.png")
    desk.keys("esc")
    desk.keys("esc")
    desk.keys("ctrl+comma")
    time.sleep(1)
    desk.settle(window)
    desk.shot(SHOTS / "45 Dense, Settings.png")
    desk.keys("esc")
    after = desk.density(0)
    time.sleep(1)
    desk.place(window, 160, 40, 1500, 960)
    desk.settle(window)
    assert dense > 96, f"{before}; still {dense} dots an inch"
    assert right, f"the field is {shape:.2f} times as wide as high, not {plain:.2f}"
    return f"{before}, {dense} dots an inch, in its right shape {took:.1f} s after the window grew; then {after}, {desk.dots(window)}"


@step("Same name, two folders: a grade typed just before the file closes")
def _():
    one, two = ONE / "Lab Report.pdf", TWO / "Lab Report.pdf"
    before = one.read_bytes()
    quit_app()
    start()  # Brings back what was open; what follows needs just these two.
    while any("Cove" != desk.title(x) for x in mine()) and len(closed := state.setdefault("closed", [])) < 40:
        closed.append(desk.title(main_window()))
        desk.keys("ctrl+w")
        time.sleep(0.4)
    show(one)
    window = show(two)
    desk.shot(SHOTS / "15 Two of one name.png")
    type_grade(window, "B+ 88")
    desk.keys("ctrl+w")
    assert desk.wait(lambda: grade(two) == "B+ 88", 15, 0.3), f"the file holds {grade(two)!r}"
    time.sleep(1)
    desk.settle(main_window())
    desk.shot(SHOTS / "16 After closing.png")
    desk.keys("ctrl+w")
    time.sleep(1)
    left = [desk.title(x) for x in mine()]
    assert not any("Lab Report" in x for x in left), f"two were open and closed, and there is still {left}"
    assert one.read_bytes() == before, "the other file of that name changed"
    show(two)
    desk.shot(SHOTS / "17 Opened again.png")
    return f"{two} holds {grade(two)!r}; the other is byte for byte the same"


@step("A grade typed just before Cove quits")
def _():
    one, two = ONE / "Lab Report.pdf", TWO / "Lab Report.pdf"
    before, held = two.read_bytes(), []
    for text in ("A- 91", "B 84", "C+ 78"):
        window = show(one)
        page_top(window)
        type_grade(window, text)
        code = quit_app()
        held.append(grade(one))
        assert code == 0, f"ended with {code}"
        assert held[-1] == text, f"typed {text!r}, the files hold {held[-1]!r} and {grade(two)!r}"
        assert two.read_bytes() == before, "the other file of that name changed"
    return f"typed and quit at once three times; the file held {held}"


@step("A grade typed just before Windows signs out")
def _():
    one = ONE / "Lab Report.pdf"
    window = show(one)
    page_top(window)
    type_grade(window, "A 95")
    may = desk.sign_out(window)
    saved = desk.wait(lambda: grade(one) == "A 95", 15, 0.3)
    code = None
    try:
        code = state["app"].wait(10)
    except subprocess.TimeoutExpired:
        pass
    assert saved, f"the file holds {grade(one)!r}; Cove answered {may}, ended with {code}"
    return f"Cove answered {may}, the file holds {grade(one)!r}, ended with {code}"


@step("A file another program holds")
def _():
    one = ONE / "Lab Report.pdf"
    window = show(one)
    page_top(window)
    held = desk.hold(one)
    try:
        type_grade(window, "C 70")
        desk.keys("ctrl+s")
        time.sleep(4)
        desk.shot(SHOTS / "18 Held by another program.png")
        assert mine(), "Cove closed"
        assert grade(one) != "C 70", "it was written all the same"
    finally:
        desk.let_go(held)
    began = time.time()
    saved = desk.wait(lambda: grade(one) == "C 70", 15, 0.3)
    took = time.time() - began
    desk.settle(window)
    desk.shot(SHOTS / "18 Let go.png")
    assert saved, f"after letting go the file holds {grade(one)!r}"
    return f"saved by itself {took:.1f} s after the other program let go: {grade(one)!r}"


@step("Six copies started at once")
def _():
    quit_app()
    names = ["Lab Report.pdf", "Notes.md", "Shore.jpg", "Mark.svg", "Coral.heic", "Tide Tables.pdf"]
    copies = [cove(ONE / name) for name in names]
    time.sleep(8)
    running = [copy for copy in copies if copy.poll() is None]
    assert len(running) == 1, f"{len(running)} copies run"
    state["app"] = running[0]
    window = main_window()
    desk.place(window, 160, 40, 1500, 960)
    desk.front(window)
    desk.settle(window)
    desk.shot(SHOTS / "19 Six at once.png")
    return f"windows: {[desk.title(x) for x in mine()]}"


@step("Maximize, full screen, minimize and back")
def _():
    window = show(ONE / "Lab Report.pdf")
    usual = desk.rect(window)
    _left, top, right, _bottom = usual
    desk.move(right - 70, top + 16)
    time.sleep(1.5)
    desk.shot(SHOTS / "20 Over Maximize.png")
    desk.click(right - 70, top + 16)
    desk.settle(window)
    desk.shot(SHOTS / "21 Maximized.png")
    big = desk.rect(window)
    assert big[2] - big[0] > usual[2] - usual[0] + 200, f"Maximize did nothing: {big}"
    desk.keys("f11")
    desk.settle(window)
    desk.shot(SHOTS / "22 Full screen.png")
    full = desk.rect(window)
    # There is no menu bar at the top of the screen, so the menu button stays.
    desk.click(24, 24)
    time.sleep(0.8)
    desk.shot(SHOTS / "22 Menu in full screen.png")
    desk.keys("esc")
    desk.keys("f11")
    desk.settle(window)
    desk.keys("win+down")
    time.sleep(1)
    back = desk.rect(window)
    desk.minimize(window)
    time.sleep(1)
    busy = desk.cpu(state["app"].pid)
    time.sleep(3)
    busy = desk.cpu(state["app"].pid) - busy
    desk.restore(window)
    desk.settle(window)
    desk.shot(SHOTS / "23 Back.png")
    return f"usual {usual}, maximized {big}, full screen {full}, back {back}, minimized it used {busy * 1000:.0f} ms in 3 s"


@step("Resize while it draws")
def _():
    window = show(ONE / "Lab Report.pdf")
    _left, _top, right, bottom = desk.rect(window)
    for number in range(4):
        desk.drag((right - 2, bottom - 2), (right - 420, bottom - 260), 40)
        desk.shot(SHOTS / f"24 Smaller {number}.png") if number == 0 else None
        desk.drag((right - 422, bottom - 262), (right - 2, bottom - 2), 40)
    desk.settle(window)
    assert state["app"].poll() is None, "Cove ended"
    return str(desk.rect(window))


@step("Drag a file in from File Explorer")
def _():
    import uiautomation as auto

    quit_app()
    window = start(ONE / "Tide Tables.pdf")
    desk.place(window, 760, 40, 1140, 960)
    subprocess.Popen(["explorer.exe", str(TWO)])
    folder = auto.WindowControl(searchDepth=1, ClassName="CabinetWClass")
    assert folder.Exists(20), "File Explorer did not open"
    desk.place(folder.NativeWindowHandle, 0, 40, 740, 700)
    item = folder.ListItemControl(NameRe="Lab Report.*")
    assert item.Exists(10), "the file is not listed"
    box = item.BoundingRectangle
    began = ((box.left + box.right) / 2, (box.top + box.bottom) / 2)
    left, top, right, bottom = desk.rect(window)
    # This is on "Open in New Tab" both before and after the Pages sidebar opens for the drag.
    desk.drag(began, ((left + right) / 2 + 200, (top + bottom) / 2), 40, 0.8, lambda: desk.shot(SHOTS / "25 Dragging in.png"))
    opened = desk.wait(lambda: any("Lab Report" in desk.title(x) for x in mine()), 15)
    desk.settle(main_window())
    desk.shot(SHOTS / "26 Dropped.png")
    folder.GetWindowPattern().Close()
    assert opened, f"titles {[desk.title(x) for x in mine()]}"
    assert (TWO / "Lab Report.pdf").is_file(), "the file left its folder"
    return desk.title(main_window())


@step("Drag a page out to File Explorer")
def _():
    import uiautomation as auto

    quit_app()
    window = start(ONE / "Lab Report.pdf")
    desk.place(window, 760, 40, 1140, 960)
    desk.keys("ctrl+alt+2")
    time.sleep(1)
    desk.settle(window)
    taken = WORK / "Taken out"
    taken.mkdir(exist_ok=True)
    subprocess.Popen(["explorer.exe", str(taken)])
    folder = auto.WindowControl(searchDepth=1, ClassName="CabinetWClass")
    assert folder.Exists(20), "File Explorer did not open"
    desk.place(folder.NativeWindowHandle, 0, 40, 740, 700)
    time.sleep(1)
    before = (ONE / "Lab Report.pdf").read_bytes()
    left, top, _right, _bottom = desk.rect(window)
    # The second page's picture, onto the folder's empty paper.
    desk.drag((left + 115, top + 520), (450, 450), 40, 1.0, lambda: desk.shot(SHOTS / "46 Taking a page out.png"))
    found = desk.wait(lambda: list(taken.glob("*.pdf")), 20, 0.3)
    time.sleep(1)
    desk.shot(SHOTS / "47 Page taken out.png")
    folder.GetWindowPattern().Close()
    desk.front(window)
    desk.keys("ctrl+alt+1")
    assert found, f"the folder holds {[x.name for x in taken.iterdir()]}"
    pages = pypdf.PdfReader(str(found[0])).pages
    words = pages[0].extract_text().splitlines()[0]
    assert len(pages) == 1 and "page 2" in words, f"{len(pages)} pages, {words!r}"
    assert (ONE / "Lab Report.pdf").read_bytes() == before, "the document it came from changed"
    return f"{found[0].name}: 1 page, {words!r}; the document it came from is unchanged"


@step("Export straight after typing a grade")
def _():
    path = ONE / "Tide Tables.pdf"
    window = show(path)
    desk.place(window, 160, 40, 1500, 960)
    desk.settle(window)
    type_grade(window, "D 65")
    desk.keys("ctrl+shift+s")
    time.sleep(1.5)
    desk.settle(window)
    x, y = middle(window)
    desk.click(x + 177, y + 154)
    time.sleep(2.5)
    desk.shot(SHOTS / "48 Export where.png")
    out = WORK / "Exported.pdf"
    # Without its ending, which the kind of file chosen adds.
    name_file(out.with_suffix(""))
    assert desk.wait(out.is_file, 20, 0.3), f"nothing was exported: {[x.name for x in WORK.iterdir()]}"
    time.sleep(1.5)
    desk.shot(SHOTS / "49 Exported.png")
    held = grade(out), len(pypdf.PdfReader(str(out)).pages)
    assert held == ("D 65", 12), f"the copy holds {held}"
    assert desk.wait(lambda: grade(path) == "D 65", 15, 0.3), f"the document holds {grade(path)!r}"
    return f"the copy has 12 pages and the grade {held[0]!r}"


@step("Rename, then delete to the Recycle Bin")
def _():
    import uiautomation as auto

    spare, renamed = ONE / "Spare.pdf", ONE / "Renamed.pdf"
    shutil.copy(TWO / "Lab Report.pdf", spare)
    window = show(spare)
    desk.keys("f2")
    time.sleep(1.2)
    desk.shot(SHOTS / "50 Rename.png")
    desk.keys("ctrl+a")
    desk.write("Renamed")
    desk.keys("enter")
    assert desk.wait(renamed.is_file, 10, 0.2) and not spare.exists(), f"{[x.name for x in ONE.iterdir()]}"
    window = show(renamed)
    left, top, _right, _bottom = desk.rect(window)
    desk.click(left + 24, top + 24)
    time.sleep(0.8)
    desk.click(left + 60, top + 67)
    time.sleep(0.8)
    desk.shot(SHOTS / "51 File menu.png")
    desk.click(left + 326, top + 389)
    box = desk.wait(lambda: next((x for x in desk.windows(state["app"].pid) if desk.kind(x) == "#32770"), None), 10)
    assert box, "no question was asked"
    question = auto.ControlFromHandle(box)
    assert question, "the question cannot be read"
    time.sleep(0.5)
    desk.shot(SHOTS / "52 Asked before deleting.png")
    assert renamed.is_file(), "the file went before the answer"
    held = renamed.read_bytes()
    button = question.ButtonControl(NameRe="Move.*")
    assert button.Exists(5), f"the question offers {[x.Name for x in question.GetChildren()]}"
    button.GetInvokePattern().Invoke()
    assert desk.wait(lambda: not renamed.exists(), 15, 0.2), "the file is still there"
    listed = subprocess.run(
        ["powershell", "-NoProfile", "-Command", "(New-Object -ComObject Shell.Application).Namespace(10).Items() | % Name"],
        capture_output=True, text=True, check=True,
    ).stdout
    assert "Renamed" in listed, f"the Recycle Bin holds {listed.split()}"
    back = "(New-Object -ComObject Shell.Application).Namespace(10).Items() | ? Name -like 'Renamed*' | % { $_.InvokeVerb('undelete') }; Start-Sleep 2"
    subprocess.run(["powershell", "-NoProfile", "-Command", back], check=True, timeout=60)
    assert desk.wait(renamed.is_file, 10, 0.2), "Restore in the Recycle Bin did not bring it back"
    assert renamed.read_bytes() == held, "what came back from the Recycle Bin is not the same"
    return "renamed in place; asked first; in the Recycle Bin, and the same file again after Restore there"


@step("Open with Cove, as File Explorer does")
def _():
    from ctypes import byref, sizeof, windll, wintypes

    class Asked(ctypes.Structure):
        _fields_ = [
            ("size", wintypes.DWORD), ("mask", wintypes.ULONG), ("window", wintypes.HWND), ("verb", wintypes.LPCWSTR),
            ("file", wintypes.LPCWSTR), ("words", wintypes.LPCWSTR), ("folder", wintypes.LPCWSTR), ("show", ctypes.c_int),
            ("app", wintypes.HINSTANCE), ("ids", ctypes.c_void_p), ("kind", wintypes.LPCWSTR), ("key", wintypes.HKEY),
            ("hot", wintypes.DWORD), ("icon", wintypes.HANDLE), ("process", wintypes.HANDLE),
        ]

    show(ONE / "Lab Report.pdf")
    said = []
    for file, kind in (("Mark.svg", "Drawing"), ("Coral.heic", "Picture"), ("Notes.md", "Markdown"), ("Tide Tables.pdf", "Pdf")):
        asked = Asked(size=sizeof(Asked), mask=1, file=str(ONE / file), kind=f"AOE234.Cove.{kind}", show=1)
        assert windll.shell32.ShellExecuteExW(byref(asked)), f"Windows would not open {file} with Cove"
        stem = Path(file).stem
        assert desk.wait(lambda stem=stem: stem in desk.title(main_window()), 20), f"{file} did not open: {desk.title(main_window())}"
        said.append(file)
    return f"{', '.join(said)}; each in the Cove that already ran"


@step("Every other kind of photo")
def _():
    import pillow_heif

    said = []
    for file in ("Kind.heic", "Kind.avif", "Kind.webp", "Kind.gif", "Kind.tiff", "Kind.bmp", "Kind.dng"):
        # All are "Kind", so the window says which only by its ending.
        began = time.time()
        start(WORK / "Kinds" / file)
        assert desk.wait(lambda file=file: any(file in desk.title(x) for x in mine()), 20), f"{file}: {[desk.title(x) for x in mine()]}"
        window = main_window()
        desk.settle(window)
        said.append(f"{file} {time.time() - began:.1f} s")
        desk.shot(SHOTS / f"56 {file}.png")
    path = WORK / "Kinds" / "Kind.heic"
    first = pillow_heif.open_heif(str(path))
    was, colours = first.size, first.info.get("icc_profile")
    window = start(path)
    desk.keys("ctrl+r")
    desk.settle(window)
    desk.keys("ctrl+s")
    turned = desk.wait(lambda: pillow_heif.open_heif(str(path)).size == was[::-1], 60, 0.5)
    desk.shot(SHOTS / "57 HEIC turned.png")
    now = pillow_heif.open_heif(str(path))
    assert turned, f"the HEIC is {now.size}, was {was}"
    return f"{'; '.join(said)}; the 12 MP HEIC turned and saved as {now.size}, {'the same' if colours and now.info.get('icc_profile') == colours else 'OTHER'} colour profile ({len(colours or b'')} bytes)"


class Ran:
    """A program somebody else started, looked after as if it were ours."""

    def __init__(self, ran: psutil.Process) -> None:
        self.ran, self.pid = ran, ran.pid

    def poll(self) -> int | None:
        return None if self.ran.is_running() else 0

    def wait(self, seconds: float = 20) -> int:
        try:
            return self.ran.wait(seconds) or 0
        except psutil.TimeoutExpired as error:
            raise subprocess.TimeoutExpired(str(self.pid), seconds) from error

    def kill(self) -> None:
        self.ran.kill()


@step("Copy File, and paste it in File Explorer")
def _():
    import uiautomation as auto

    path, put = ONE / "Handout.pdf", WORK / "Pasted"
    shutil.copy(ONE / "Tide Tables.pdf", path)
    put.mkdir(exist_ok=True)
    window = show(path)
    desk.place(window, 760, 40, 1140, 960)
    desk.settle(window)
    type_grade(window, "C 77")
    _left, top, right, _bottom = desk.rect(window)
    desk.click(right - 216, top + 26)
    time.sleep(1.5)
    desk.shot(SHOTS / "56 Copy File.png")
    desk.click(right - 168, top + 112)
    assert desk.wait(lambda: grade(path) == "C 77", 15, 0.3), f"the document holds {grade(path)!r}"
    time.sleep(2)
    # Another program puts another file in its place before anything is pasted.
    shutil.copy(TWO / "Lab Report.pdf", path)
    subprocess.Popen(["explorer.exe", str(put)])
    folder = auto.WindowControl(searchDepth=1, ClassName="CabinetWClass")
    assert folder.Exists(20), "File Explorer did not open"
    desk.place(folder.NativeWindowHandle, 0, 40, 740, 700)
    desk.click(450, 450)
    desk.keys("ctrl+v")
    pasted = put / "Handout.pdf"
    found = desk.wait(lambda: pasted.is_file() and pasted.stat().st_size, 20, 0.3)
    time.sleep(1)
    desk.shot(SHOTS / "57 Pasted.png")
    folder.GetWindowPattern().Close()
    desk.front(window)
    assert found, f"the folder holds {[x.name for x in put.iterdir()]}"
    held = grade(pasted), len(pypdf.PdfReader(str(pasted)).pages)
    assert held == ("C 77", 12), f"what was pasted holds {held}"
    return "the pasted file has the grade typed just before and all 12 pages, though the original was replaced in between"


@step("Windows' share sheet")
def _():
    """With an ordinary person's rights. This script has an administrator's, and Windows
    shares nothing for a program that runs with those."""
    path = ONE / "Lab Report.pdf"
    quit_app()
    ran = psutil.Process(desk.as_person([str(USED), str(path)]))
    state["app"] = Ran(ran)
    window = main_window()
    shell = next(x.pid for x in psutil.process_iter(["name"]) if x.info["name"] == "explorer.exe")
    rights = {name: "administrator" if desk.elevated(pid) else "ordinary" for name, pid in (("this script", os.getpid()), ("File Explorer", shell), ("Cove", ran.pid))}
    desk.place(window, 160, 40, 1500, 960)
    desk.front(window)
    desk.settle(window)
    desk.keys("home")
    desk.settle(window)
    type_grade(window, "S 12")  # Shared only once it is saved.
    _left, top, right, _bottom = desk.rect(window)
    desk.click(right - 216, top + 26)
    time.sleep(1.5)
    before = {x: desk.title(x) for x in desk.windows()}
    desk.shot(SHOTS / "54 Before the share sheet.png", window)
    desk.click(right - 136, top + 67)
    fronts, calm, began = [], None, time.time()
    while (past := time.time() - began) < 14:
        front = desk.user.GetForegroundWindow()
        if not fronts or fronts[-1][1] != front:
            fronts.append((round(past, 1), front, desk.kind(front) or "nothing"))
        if calm is None and past > 3:  # The menu is gone by now.
            calm = desk.shot(SHOTS / "55 Share sheet.png", window)
        time.sleep(0.05)
    after = desk.shot(SHOTS / "56 Ten seconds later.png", window)
    held = grade(path)
    new = [f"{desk.title(x)!r} {desk.kind(x)}" for x in desk.windows() if x not in before]
    # Cove's words are at the bottom, for ten seconds, below where Windows opens its own.
    foot = (0, calm.height - 130, calm.width, calm.height)
    changed = ImageChops.difference(calm.convert("RGB").crop(foot), after.convert("RGB").crop(foot)).getbbox()
    said = changed is not None and changed[2] - changed[0] > 250 and changed[3] - changed[1] > 25
    desk.keys("esc")
    desk.front(window)
    quit_app()
    assert held == "S 12", f"the file being shared held {held!r}"
    seen = f"{rights}; in front {[(at, kind) for at, _, kind in fronts]}; the grade typed just before was in the file"
    if new:
        assert not said, f"{new} opened, and yet the picture changed at {changed}; {seen}"
        return f"{new[0]} opened; {seen}"
    # Windows 11's own generation opens one. Where none opens Cove has to say so.
    assert sys.getwindowsversion().build < 26100, f"no Share window; {seen}"
    assert said, f"nothing opened and Cove said nothing, changed {changed}; {seen}"
    return f"NO SHARE WINDOW OPENED, and Cove said so at {changed}; {seen}"


@step("Slideshow and signatures")
def _():
    window = show(ONE / "Lab Report.pdf")
    desk.keys("ctrl+alt+p")
    time.sleep(1.5)
    desk.settle(window)
    desk.keys("right")
    time.sleep(1)
    desk.shot(SHOTS / "53 Slideshow.png")
    desk.keys("esc")
    time.sleep(1)
    window = show(ONE / "Tide Tables.pdf")
    desk.place(window, 160, 40, 1500, 960)
    desk.settle(window)
    x, y = middle(window)
    desk.click(x, y)
    desk.keys("p")
    time.sleep(0.8)
    desk.settle(window)
    left, top, _right, _bottom = desk.rect(window)
    desk.click(left + 937, top + 105)
    time.sleep(1.2)
    desk.settle(window)
    desk.shot(SHOTS / "54 Sign.png")
    desk.keys("esc")
    desk.keys("esc")
    desk.keys("v")


@step("Print")
def _():
    show(ONE / "Lab Report.pdf")
    desk.keys("ctrl+p")
    time.sleep(3)
    desk.shot(SHOTS / "27 Print.png")
    # "Microsoft Print to PDF" asks where to, then writes a file.
    desk.keys("enter")
    where = desk.wait(lambda: [x for x in desk.windows(state["app"].pid) if "Save Print" in desk.title(x)], 40, 0.3)
    assert where, "Windows did not ask where to print to"
    time.sleep(2)
    desk.shot(SHOTS / "27 Print where.png")
    printed = WORK / "Printed.pdf"
    name_file(printed)
    sizes: list[int] = []

    def whole() -> bool:
        sizes.append(printed.stat().st_size if printed.is_file() else 0)
        return sizes[-1] > 1000 and sizes[-4:] == [sizes[-1]] * 4

    found = desk.wait(whole, 60, 0.5)
    desk.shot(SHOTS / "27 Printed.png")
    kinds = [(desk.kind(x), desk.title(x)) for x in desk.windows(state["app"].pid)]
    assert found, f"nothing was printed; windows {kinds}"
    pages, few = pypdf.PdfReader(str(printed)).pages, pypdf.PdfWriter()
    for page in pages[:2]:
        few.add_page(page)
    few.write(OUT / "Printed, the first two pages.pdf")
    return f"{len(pages)} pages, {printed.stat().st_size} bytes"


@step("Start again after quitting")
def _():
    show(ONE / "Notes.md")
    titles = [desk.title(x) for x in mine()]
    code = quit_app()
    start()
    desk.shot(SHOTS / "28 Started again.png")
    return f"ended with {code}; before {titles}, after {[desk.title(x) for x in mine()]}"


def libraries(folder: Path, program: psutil.Process | None = None) -> set[Path]:
    """What Cove, or another program, has loaded from `folder`."""
    maps = (program or psutil.Process(state["app"].pid)).memory_maps()
    return {Path(x.path) for x in maps if Path(x.path).suffix.lower() == ".dll" and Path(x.path).parent == folder}


def loaded_from(folder: Path) -> list[str]:
    """Every library that any program has loaded from `folder`, and which program."""
    said = []
    for program in psutil.process_iter(["name"]):
        try:
            said += [f"{library.name} by {program.info['name']}" for library in libraries(folder, program)]
        except (psutil.Error, OSError):  # A guarded program of Windows' own, or one that has ended.
            pass
    return sorted(said)


@step("Libraries put beside the program")
def _():
    """Copies of Windows' own, so one that is taken shows only by where it was loaded from."""
    system = Path(os.environ["SystemRoot"]) / "System32"

    def use() -> None:
        window = show(ONE / "Lab Report.pdf")
        desk.keys("ctrl+o")
        time.sleep(3)
        desk.keys("esc")
        desk.settle(window)

    use()
    used = {x.name.lower() for x in libraries(system)}
    assert "d3d12.dll" in used and len(used) > 40, f"it uses {sorted(used)}"
    quit_app()
    put = [USED.parent / name for name in used if not (USED.parent / name).exists()]
    taken: list[str] = []

    def cleared() -> bool:
        """A virus scanner can hold a new file for a while."""
        for library in put:
            try:
                library.unlink(missing_ok=True)
            except PermissionError:
                pass
        return not any(library.exists() for library in put)

    try:
        for library in put:
            # The content alone: some of Windows' own are marked read-only, and could not be removed.
            shutil.copyfile(system / library.name, library)
        use()
        taken = loaded_from(USED.parent)
        quit_app()
    finally:
        late = ""
        if not desk.wait(cleared, 10, 0.5):
            # Whoever still holds one: a program Cove started would have taken it.
            taken += loaded_from(USED.parent)
            late = f"; held for more than 10 s by no program that loaded it: {[x.name for x in put if x.exists()]}"
            desk.wait(cleared, 60, 1)
    left = [x.name for x in put if x.exists()]
    assert not taken and not left, f"taken from beside the program: {taken}; still there: {left}{late}"
    return f"none of {len(put)} was taken, by Cove or any other program{late}"


@step("How long starting takes")
def _():
    quit_app()
    said = []
    trial = IN / "Cove.Trial.exe"
    for number in range(3):
        began = time.time()
        state["app"] = subprocess.Popen(
            [str(trial), str(ONE / "Lab Report.pdf")], stdout=(OUT / f"start {number}.txt").open("wb"), stderr=subprocess.STDOUT
        )
        main_window()
        shown = time.time() - began
        time.sleep(3)
        said.append(f"{shown:.2f} s")
        quit_app()
        said[-1] += " " + "; ".join((OUT / f"start {number}.txt").read_text("utf-8", "replace").split("\n"))
    return " | ".join(said)


@step("The graphics card goes away")
def _():
    trial = IN / "Cove.Trial.exe"
    if not trial.is_file():
        return "not tried: this build has no trial program"
    quit_app()
    window = start(ONE / "Lab Report.pdf", program=trial, env={"COVE_LOSE_GRAPHICS": "9"})
    before = desk.settle(window)
    desk.shot(SHOTS / "29 Before the card goes.png")
    time.sleep(10)
    left, top, right, bottom = desk.rect(window)
    desk.move((left + right) / 2, (top + bottom) / 2)
    desk.wheel(-120, 5, 0.1)
    after = desk.settle(window)
    desk.shot(SHOTS / "30 After it went.png")
    assert state["app"].poll() is None, f"Cove ended with {state['app'].poll()}"
    assert before.tobytes() != after.tobytes(), "nothing is drawn any more"
    assert len(after.convert("RGB").resize((60, 40)).getcolors(4000) or []) > 20, "the window is empty"
    code = quit_app()
    said = (OUT / f"program {state['started']:02}.txt").read_text("utf-8", "replace")
    said = next((line for line in said.splitlines() if line.startswith("trial: ")), "nothing said")
    assert "went away and drawing began anew" in said, said
    return f"{said}; ended with {code}"


@step("A crash is written down")
def _():
    """Outside Rust's own checks, on the thread that runs the windows."""
    trial = IN / "Cove.Trial.exe"
    quit_app()
    start(ONE / "Lab Report.pdf", program=trial, env={"COVE_CRASH": "6"})
    code = state["app"].wait(30) & 0xFFFFFFFF
    state["ended"] = state["app"]
    said = (OUT / f"program {state['started']:02}.txt").read_text("utf-8", "replace")
    heard = [line for line in said.splitlines() if line.startswith("crash")]
    notes = [(note, note.read_text("utf-8", "replace")) for note in LOCAL.rglob("crash-notes.txt")]
    # A program for trials that wrote into the installed Cove's own folder would be one built for people to use.
    told = [line for note, text in notes if note.parent.name == "Cove Dev" for line in text.splitlines() if "0xc0000005" in line]
    for note, text in notes:  # Meant, so not one to be found below.
        note.write_text("\n".join(line for line in text.splitlines() if "0xc0000005" not in line), "utf-8")
    start(ONE / "Lab Report.pdf")  # The real one again, to quit it below.
    assert code == 0xC0000005 and told, f"ended with {code:#x}, notes {told}, {heard}"
    return told[-1][:300]


@step("Ended by itself", always=True)
def _():
    """Whether Cove ever went away unasked, and what it and Windows wrote down about it."""
    for note in LOCAL.rglob("crash-notes.txt"):
        shutil.copy(note, OUT / f"crash notes {note.parent.name}.txt")
        gone.extend(line for line in note.read_text("utf-8", "replace").splitlines() if "|" in line)
    meant = f"{state['ended'].pid:X}" if state.get("ended") else "none"
    ask = "Get-WinEvent -FilterHashtable @{LogName='Application';Level=2} -MaxEvents 30 | Where-Object { $_.Message -match 'Cove' -and $_.Message -notmatch '0x" + meant + "\\b' } | Format-List TimeCreated,Message"
    said = subprocess.run(["powershell", "-NoProfile", "-Command", ask], capture_output=True, text=True, check=False).stdout.strip()
    if said:
        gone.append(said)
    assert not gone, "\n".join(gone)


@step("Quit", always=True)
def _():
    if state.get("app") is None:
        return "never started"
    code = quit_app()
    kept = LOCAL / "Cove"
    if kept.is_dir():
        shutil.copytree(kept, OUT / "kept by Cove", dirs_exist_ok=True)
    assert code == 0, f"ended with {code}"
    names = [str(p.relative_to(kept)) for p in kept.rglob("*") if p.is_file()]
    return f"{len(names)} files kept: {names[:20]}"


def leads_to(link: Path) -> str:
    read = f"(New-Object -ComObject WScript.Shell).CreateShortcut('{link}').TargetPath"
    return subprocess.run(["powershell", "-NoProfile", "-Command", read], capture_output=True, text=True, check=True).stdout.strip()


@step("Names that are not Cove's")
def _():
    menu = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs"
    subprocess.run([str(PROGRAM), "--uninstall", "--quiet"], timeout=60, check=True)
    assert desk.wait(lambda: not PROGRAM.exists() and not (menu / "Cove.lnk").exists(), 30), "it was not removed"
    make = f"$s = (New-Object -ComObject WScript.Shell).CreateShortcut('{menu / 'Cove.lnk'}'); $s.TargetPath = \"$env:windir\\notepad.exe\"; $s.Save()"
    subprocess.run(["powershell", "-NoProfile", "-Command", make], check=True, timeout=60)
    PROGRAM.parent.mkdir(parents=True, exist_ok=True)
    with winreg.CreateKey(winreg.HKEY_CURRENT_USER, LISTED + r"\Cove") as key:
        winreg.SetValueEx(key, "DisplayName", 0, winreg.REG_SZ, "Another Cove")
    others = [PROGRAM.with_name(x) for x in ("Cove before class.txt", "Cove new idea.exe")]
    for other in others:
        other.write_text("not Cove's", "utf-8")
    PROGRAM.write_text("MZ, another program called Cove", "utf-8")
    refused = subprocess.run([str(IN / "Cove Setup.exe"), "--install"], timeout=60, capture_output=True, text=True, check=False)
    assert refused.returncode == 1 and PROGRAM.read_text("utf-8").startswith("MZ, another"), f"{refused.returncode} {refused.stderr}"
    PROGRAM.unlink()
    for _again in range(2):  # The second time puts one Cove in place of another.
        subprocess.run([str(IN / "Cove Setup.exe"), "--install"], timeout=60, check=True)
    assert leads_to(menu / "Cove.lnk").lower().endswith("notepad.exe"), f"Cove.lnk now leads to {leads_to(menu / 'Cove.lnk')}"
    assert Path(leads_to(menu / "Cove 2.lnk")) == PROGRAM, f"Cove 2.lnk leads to {leads_to(menu / 'Cove 2.lnk')!r}"
    assert not (menu / "Cove 3.lnk").exists(), "the second time made another shortcut"
    # One of Cove's own from a time when more names were taken.
    shutil.copyfile(menu / "Cove 2.lnk", menu / "Cove 4.lnk")
    state["others"] = [*others, menu / "Cove.lnk"]
    state["shortcuts"] = [menu / "Cove 2.lnk", menu / "Cove 4.lnk"]
    return "a shortcut named Cove that is not Cove's stayed as it was, and so did files with names like Cove's own; another program called Cove was not replaced"


@step("Remove", always=True)
def _():
    mine_too = PROGRAM.with_name("My own notes.txt")
    mine_too.write_text("not Cove's", "utf-8")
    subprocess.run([str(PROGRAM), "--uninstall", "--quiet"], timeout=60, check=True)
    assert desk.wait(lambda: not PROGRAM.exists(), 30), "the program is still there"
    time.sleep(1)
    assert not LICENSES.exists(), "the licenses are still there"
    lost = [x.name for x in (mine_too, *state.get("others", [])) if not x.is_file()]
    assert not lost, f"files of the person's own went too: {lost}"
    left = [x.name for x in state.get("shortcuts", []) if x.exists()]
    assert not left, f"Cove's shortcuts are still there: {left}"
    if state.get("shortcuts"):
        assert registry(LISTED + r"\Cove", "DisplayName") == "Another Cove", "another program's entry in Settings was changed"
    try:
        registry(LISTED + r"\AOE234.Cove", "DisplayName")
    except FileNotFoundError:
        return "program and uninstall entry gone, a file of the person's own beside it kept"
    raise AssertionError("the uninstall entry is still there")


if state.get("app") and state["app"].poll() is None:
    state["app"].kill()
for empty in OUT.glob("program *.txt"):
    if not empty.stat().st_size:
        empty.unlink(missing_ok=True)
OUT.mkdir(parents=True, exist_ok=True)
(OUT / "steps.json").write_text(json.dumps(results, indent=1), "utf-8")
good = sum(r["ok"] for r in results)
(OUT / "steps.txt").write_text(
    f"{good} of {len(results)} steps passed\n" + "\n".join(f"{'ok  ' if r['ok'] else 'FAIL'} {r['step']}: {r['said']}" for r in results), "utf-8"
)
sys.exit(0 if good == len(results) else 1)
