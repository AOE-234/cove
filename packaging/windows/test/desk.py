"""Real mouse, keyboard and screen of the Windows machine, without any library but Pillow."""

import collections
import ctypes
import statistics
import subprocess
import time
from ctypes import wintypes as w
from pathlib import Path

from PIL import Image, ImageChops, ImageGrab

user = ctypes.WinDLL("user32", use_last_error=True)
dwm = ctypes.WinDLL("dwmapi")
kernel = ctypes.WinDLL("kernel32", use_last_error=True)
user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))


class MouseInput(ctypes.Structure):
    _fields_ = [("dx", w.LONG), ("dy", w.LONG), ("data", w.DWORD), ("flags", w.DWORD), ("time", w.DWORD), ("extra", ctypes.c_size_t)]


class KeyInput(ctypes.Structure):
    _fields_ = [("vk", w.WORD), ("scan", w.WORD), ("flags", w.DWORD), ("time", w.DWORD), ("extra", ctypes.c_size_t)]


class Union(ctypes.Union):
    _fields_ = [("mouse", MouseInput), ("key", KeyInput)]


class Input(ctypes.Structure):
    _anonymous_ = ("body",)
    _fields_ = [("kind", w.DWORD), ("body", Union)]


def send(*events: Input) -> None:
    array = (Input * len(events))(*events)
    if user.SendInput(len(events), array, ctypes.sizeof(Input)) != len(events):
        raise OSError(f"SendInput failed: {ctypes.get_last_error()}")


def mouse(flags: int, data: int = 0) -> None:
    send(Input(0, Union(mouse=MouseInput(0, 0, data & 0xFFFFFFFF, flags, 0, 0))))


def move(x: float, y: float) -> None:
    width, height = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
    at = MouseInput(round(x * 65535 / (width - 1)), round(y * 65535 / (height - 1)), 0, 0x8001, 0, 0)
    send(Input(0, Union(mouse=at)))
    time.sleep(0.03)


def click(x: float, y: float, right: bool = False, times: int = 1) -> None:
    move(x, y)
    time.sleep(0.08)
    for _ in range(times):
        mouse(0x0008 if right else 0x0002)
        time.sleep(0.03)
        mouse(0x0010 if right else 0x0004)
        time.sleep(0.05)


def drag(start: tuple[float, float], end: tuple[float, float], steps: int = 30, hold: float = 0.0, before=None) -> None:
    move(*start)
    time.sleep(0.15)
    mouse(0x0002)
    time.sleep(0.1)
    for step in range(1, steps + 1):
        part = step / steps
        move(start[0] + (end[0] - start[0]) * part, start[1] + (end[1] - start[1]) * part)
    time.sleep(0.2 + hold)
    if before:
        before()
    mouse(0x0004)


def wheel(units: int, count: int = 1, gap: float = 0.05) -> None:
    for _ in range(count):
        mouse(0x0800, units)
        time.sleep(gap)


class PointerInfo(ctypes.Structure):
    _fields_ = [("kind", w.DWORD), ("id", w.DWORD), ("frame", w.DWORD), ("flags", w.DWORD), ("device", w.HANDLE), ("window", w.HWND)]
    _fields_ += [("at", w.POINT), ("fine", w.POINT), ("raw", w.POINT), ("fine_raw", w.POINT), ("time", w.DWORD), ("history", w.DWORD)]
    _fields_ += [("data", w.INT), ("keys", w.DWORD), ("count", ctypes.c_uint64), ("change", ctypes.c_int)]


class FingerInfo(ctypes.Structure):
    _fields_ = [("pointer", PointerInfo), ("flags", w.DWORD), ("mask", w.DWORD), ("contact", w.RECT), ("contact_raw", w.RECT)]
    _fields_ += [("orientation", w.DWORD), ("pressure", w.DWORD)]


class PenInfo(ctypes.Structure):
    _fields_ = [("pointer", PointerInfo), ("flags", w.DWORD), ("mask", w.DWORD), ("pressure", w.DWORD), ("rotation", w.DWORD), ("tilt_x", w.INT), ("tilt_y", w.INT)]


class PointerUnion(ctypes.Union):
    _fields_ = [("finger", FingerInfo), ("pen", PenInfo)]


class PointerType(ctypes.Structure):
    _anonymous_ = ("body",)
    _fields_ = [("kind", w.DWORD), ("body", PointerUnion)]


FINGER, PEN = 2, 3
DOWN, STAYS, UP = 0x10006, 0x20006, 0x40000
devices: dict[int, ctypes.c_void_p] = {}


def pointers(kind: int, flags: int, places: list[tuple[float, float]]) -> None:
    """Puts fingers, or a pen, on a screen that has neither, as Windows' own test tools do."""
    if kind not in devices:
        user.CreateSyntheticPointerDevice.restype = ctypes.c_void_p
        devices[kind] = ctypes.c_void_p(user.CreateSyntheticPointerDevice(kind, 5 if kind == FINGER else 1, 1))
        assert devices[kind].value, f"no such device: {ctypes.WinError(ctypes.get_last_error())}"
    array = (PointerType * len(places))()
    for number, (x, y) in enumerate(places):
        array[number].kind = kind
        info = array[number].finger if kind == FINGER else array[number].pen
        at = info.pointer
        at.kind, at.id, at.flags, at.at = kind, number, flags, w.POINT(round(x), round(y))
        info.mask, info.pressure = (4, 512) if kind == FINGER else (1, 512)
    if not user.InjectSyntheticPointerInput(devices[kind], array, len(places)):
        raise OSError(f"the touch was refused: {ctypes.WinError(ctypes.get_last_error())}")


def tap(x: float, y: float, hold: float = 0.06, kind: int = FINGER) -> None:
    pointers(kind, DOWN, [(x, y)])
    end = time.time() + hold
    while time.time() < end:
        time.sleep(0.03)
        pointers(kind, STAYS, [(x, y)])
    pointers(kind, UP, [(x, y)])


def slide(
    starts: list[tuple[float, float]], ends: list[tuple[float, float]], seconds: float = 0.4, kind: int = FINGER, stop: bool = True
) -> None:
    """Moves one finger or more over the screen, all at once, and stops before lifting unless it is a flick."""
    pointers(kind, DOWN, starts)
    steps = max(2, round(seconds / 0.016))
    for step in range(1, steps + (8 if stop else 1)):
        part = min(1.0, step / steps)
        pointers(kind, STAYS, [(a + (c - a) * part, b + (d - b) * part) for (a, b), (c, d) in zip(starts, ends)])
        time.sleep(0.016)
    pointers(kind, UP, ends)


VK = {"ctrl": 0x11, "shift": 0x10, "alt": 0x12, "enter": 0x0D, "esc": 0x1B, "tab": 0x09, "f2": 0x71, "f3": 0x72, "f10": 0x79, "f11": 0x7A}
VK |= {"down": 0x28, "up": 0x26, "left": 0x25, "right": 0x27, "pgdn": 0x22, "pgup": 0x21, "delete": 0x2E, "home": 0x24, "win": 0x5B, "f4": 0x73, "comma": 0xBC, "backslash": 0xDC}


def keys(chord: str) -> None:
    codes = [VK.get(part) or ord(part.upper()) for part in chord.split("+")]
    for code in codes:
        send(Input(1, Union(key=KeyInput(code, 0, 0, 0, 0))))
    for code in reversed(codes):
        send(Input(1, Union(key=KeyInput(code, 0, 2, 0, 0))))
    time.sleep(0.1)


def write(text: str) -> None:
    for letter in text:
        for up in (0, 2):
            send(Input(1, Union(key=KeyInput(0, ord(letter), 4 | up, 0, 0))))
        time.sleep(0.02)


def title(window: int) -> str:
    words = ctypes.create_unicode_buffer(512)
    user.GetWindowTextW(window, words, 512)
    return words.value


def kind(window: int) -> str:
    words = ctypes.create_unicode_buffer(256)
    user.GetClassNameW(window, words, 256)
    return words.value


def windows(pid: int | None = None) -> list[int]:
    """Visible top-level windows, front first, of the process `pid`."""
    found: list[int] = []

    @ctypes.WINFUNCTYPE(w.BOOL, w.HWND, w.LPARAM)
    def each(window: int, _: int) -> bool:
        owner, hidden = w.DWORD(), w.DWORD()
        user.GetWindowThreadProcessId(window, ctypes.byref(owner))
        dwm.DwmGetWindowAttribute(window, 14, ctypes.byref(hidden), 4)
        if user.IsWindowVisible(window) and not hidden.value and (pid is None or owner.value == pid):
            found.append(window)
        return True

    user.EnumWindows(each, 0)
    return found


def rect(window: int) -> tuple[int, int, int, int]:
    box = w.RECT()
    if dwm.DwmGetWindowAttribute(window, 9, ctypes.byref(box), ctypes.sizeof(box)) != 0:
        user.GetWindowRect(window, ctypes.byref(box))
    return box.left, box.top, box.right, box.bottom


def place(window: int, x: int, y: int, width: int, height: int) -> None:
    user.SetWindowPos(window, 0, x, y, width, height, 0x0004)
    time.sleep(0.4)


def front(window: int) -> None:
    user.SetForegroundWindow(window)
    time.sleep(0.2)


def minimize(window: int) -> None:
    user.ShowWindow(window, 6)


def restore(window: int) -> None:
    user.ShowWindow(window, 9)


def sign_out(window: int) -> int:
    """Asks the window as Windows does when the person signs out, and gives its first answer."""
    user.SendMessageW.restype = ctypes.c_ssize_t
    may = user.SendMessageW(window, 0x0011, 0, -0x80000000)
    if may:
        user.SendMessageW(window, 0x0016, 1, -0x80000000)
    return may


class Times(ctypes.Structure):
    _fields_ = [("low", w.DWORD), ("high", w.DWORD)]


def process(pid: int) -> ctypes.c_void_p:
    kernel.OpenProcess.restype = ctypes.c_void_p
    return ctypes.c_void_p(kernel.OpenProcess(0x1000 | 0x10, False, pid))


def elevated(pid: int) -> bool:
    """Whether a process runs as administrator."""
    advapi, token, said, size = ctypes.WinDLL("advapi32"), ctypes.c_void_p(), ctypes.c_uint32(), ctypes.c_uint32()
    advapi.OpenProcessToken(process(pid), 8, ctypes.byref(token))
    known = advapi.GetTokenInformation(token, 20, ctypes.byref(said), 4, ctypes.byref(size))
    assert known, f"nothing is known of process {pid}"
    return bool(said.value)


def as_person(words: list[str]) -> int:
    """Starts a program with the rights an ordinary person has, not this script's: the
    token Windows itself would have filtered at signing in."""

    class Label(ctypes.Structure):
        _fields_ = [("sid", ctypes.c_void_p), ("attributes", ctypes.c_uint32)]

    class Startup(ctypes.Structure):
        _fields_ = [("size", w.DWORD), ("a", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR), ("rest", ctypes.c_byte * 72)]

    class Made(ctypes.Structure):
        _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]

    advapi = ctypes.WinDLL("advapi32", use_last_error=True)
    own, less, sid = w.HANDLE(), w.HANDLE(), ctypes.c_void_p()

    def did(answer: int, what: str) -> None:
        assert answer, f"{what}: {ctypes.WinError(ctypes.get_last_error())}"

    kernel.GetCurrentProcess.restype = w.HANDLE
    did(advapi.OpenProcessToken(w.HANDLE(kernel.GetCurrentProcess()), 0xF01FF, ctypes.byref(own)), "own rights")
    did(advapi.CreateRestrictedToken(own, 4, 0, None, 0, None, 0, None, ctypes.byref(less)), "fewer rights")
    did(advapi.ConvertStringSidToSidW("S-1-16-8192", ctypes.byref(sid)), "the usual level")
    label = Label(sid, 0x20)
    did(advapi.SetTokenInformation(less, 25, ctypes.byref(label), ctypes.sizeof(label) + advapi.GetLengthSid(sid)), "level")
    startup, made = Startup(size=ctypes.sizeof(Startup)), Made()
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(words))
    did(advapi.CreateProcessAsUserW(less, None, line, None, None, False, 0, None, None, ctypes.byref(startup), ctypes.byref(made)), "start")
    return made.pid


def cpu(pid: int) -> float:
    """Seconds of processor time the program has used."""
    handle, times = process(pid), [Times() for _ in range(4)]
    kernel.GetProcessTimes(handle, *map(ctypes.byref, times))
    kernel.CloseHandle(handle)
    return sum(t.high << 32 | t.low for t in times[2:]) / 1e7


def threads(pid: int) -> dict[tuple[int, str], float]:
    """Seconds of processor time each of the program's threads has used, by number and name."""
    import psutil

    kernel.OpenThread.restype = ctypes.c_void_p
    found = {}
    for thread in psutil.Process(pid).threads():
        handle, name = ctypes.c_void_p(kernel.OpenThread(0x0800, False, thread.id)), ctypes.c_wchar_p()
        kernel.GetThreadDescription(handle, ctypes.byref(name))
        found[thread.id, name.value or ""] = thread.user_time + thread.system_time
        kernel.CloseHandle(handle)
    return found


def animations(on: bool) -> bool:
    """Settings > Accessibility > Visual effects > Animation effects, and how it was."""
    before = w.BOOL()
    user.SystemParametersInfoW(0x1042, 0, ctypes.byref(before), 0)
    user.SystemParametersInfoW(0x1043, 0, ctypes.c_void_p(int(on)), 3)
    return bool(before.value)


def memory(pid: int) -> int:
    """Bytes of memory only this program uses."""
    counters = (ctypes.c_size_t * 10)()
    counters[0] = ctypes.sizeof(counters)
    handle = process(pid)
    kernel.K32GetProcessMemoryInfo(handle, ctypes.byref(counters), ctypes.sizeof(counters))
    kernel.CloseHandle(handle)
    return counters[9]


def hold(path: Path) -> ctypes.c_void_p:
    """Opens the file as a program that lets others read but not change it."""
    kernel.CreateFileW.restype = ctypes.c_void_p
    return ctypes.c_void_p(kernel.CreateFileW(str(path), 0x80000000, 1, None, 3, 0, None))


def let_go(handle: ctypes.c_void_p) -> None:
    kernel.CloseHandle(handle)


def spots(window: int, colour: tuple[int, int, int], part: tuple[float, float]) -> list[tuple[int, int]]:
    """Where the window has this colour, between two parts of its width."""
    left, top, right, bottom = rect(window)
    left, right = round(left + (right - left) * part[0]), round(left + (right - left) * part[1])
    picture = ImageGrab.grab(bbox=(left, top, right, bottom)).convert("RGB")
    raw = picture.tobytes()
    found = [
        (left + x, top + y)
        for y in range(0, picture.height, 3)
        for x in range(0, picture.width, 3)
        if all(abs(raw[(y * picture.width + x) * 3 + part] - colour[part]) <= 6 for part in range(3))
    ]
    return found if len(found) >= 20 else []


def find(window: int, colour: tuple[int, int, int], part: tuple[float, float] = (0, 1)) -> tuple[float, float] | None:
    """The middle of what has this colour in the window."""
    found = spots(window, colour, part)
    return (statistics.mean(x for x, _ in found), statistics.mean(y for _, y in found)) if found else None


def shape(window: int, colour: tuple[int, int, int]) -> float:
    """How many times wider than high what has this colour is."""
    bands = ImageGrab.grab(bbox=rect(window)).convert("RGB").split()
    near = [band.point([255 * (abs(value - wanted) <= 6) for value in range(256)]) for band, wanted in zip(bands, colour)]
    left, top, right, bottom = ImageChops.darker(ImageChops.darker(near[0], near[1]), near[2]).getbbox() or (0, 0, 1, 1)
    return (right - left) / (bottom - top)


def menu(pid: int) -> int | None:
    """The menu of Windows' own kind the program shows."""
    return next((x for x in windows(pid) if kind(x) == "#32768"), None)


def shot(path: Path, window: int | None = None) -> Image.Image:
    picture = ImageGrab.grab(bbox=rect(window) if window else None, all_screens=False)
    path.parent.mkdir(parents=True, exist_ok=True)
    picture.save(path)
    return picture


def wait(check, seconds: float = 20.0, gap: float = 0.02):
    """What `check` finds. A file Cove is putting in place at that moment cannot be read: not yet."""
    end = time.time() + seconds
    refused = None
    while time.time() < end:
        try:
            if found := check():
                return found
            refused = None
        except PermissionError as error:
            refused = error
        time.sleep(gap)
    if refused:
        raise refused
    return None


def settle(window: int, seconds: float = 6.0) -> Image.Image:
    """Waits until the window's picture stays the same for a moment."""
    end = time.time() + seconds
    last = ImageGrab.grab(bbox=rect(window))
    still = 0
    while time.time() < end and still < 3:
        time.sleep(0.15)
        now = ImageGrab.grab(bbox=rect(window))
        still = still + 1 if now.tobytes() == last.tobytes() else 0
        last = now
    return last


def set_resolution(width: int, height: int) -> str:
    script = f"Set-DisplayResolution -Width {width} -Height {height} -Force"
    done = subprocess.run(["powershell", "-NoProfile", "-Command", script], capture_output=True, text=True, check=False)
    return f"{user.GetSystemMetrics(0)}x{user.GetSystemMetrics(1)} {done.stderr.strip()[:200]}"


def density(steps: int) -> str:
    """Makes everything on the screen larger by `steps` of the choices in Settings > Display."""
    done = user.SystemParametersInfoW(0x009F, steps, None, 1)
    time.sleep(1)
    return "set" if done else "refused"


def dots(window: int) -> int:
    """Dots an inch the window draws for; 96 is a plain screen."""
    return user.GetDpiForWindow(window)


class Region(ctypes.Structure):
    _fields_ = [("base", ctypes.c_size_t), ("whole", ctypes.c_size_t), ("first", ctypes.c_ulong), ("part", ctypes.c_ulong)]
    _fields_ += [("size", ctypes.c_size_t), ("state", ctypes.c_ulong), ("protect", ctypes.c_ulong), ("kind", ctypes.c_ulong)]


def regions(pid: int) -> str:
    """The program's own memory by the size of the pieces it was asked for in."""
    walk, handle = kernel.VirtualQueryEx, ctypes.c_void_p(kernel.OpenProcess(0x400 | 0x10, False, pid))
    walk.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p, ctypes.c_size_t]
    walk.restype = ctypes.c_size_t
    at, region, pieces = 0, Region(), collections.Counter()
    while walk(handle, at, ctypes.byref(region), ctypes.sizeof(region)):
        if region.state == 0x1000 and region.kind == 0x20000:
            pieces[region.whole] += region.size
        at = region.base + region.size
    kernel.CloseHandle(handle)
    sizes = collections.Counter(round(size / 2**20, 1) for size in pieces.values())
    most = sorted(sizes.items(), key=lambda x: -x[0] * x[1])[:14]
    return f"{sum(pieces.values()) >> 20} MB: " + ", ".join(f"{count} x {size}" for size, count in most)
