"""Builds every test for Windows and packs them for a Windows machine, on a Mac set up as the README says.

    python3 packaging/windows/test/pack.py OUT

Leaves OUT/tests.tar.zst, which holds the test programs with a list of them, and OUT/files.tar.zst, which holds the files
they read. Those go to the root of a drive: a test looks for its files where they were when it was built.

    python3 packaging/windows/test/pack.py --only-libraries

takes everything made from the source here out of the build's folder. What is left, the libraries of others as they come,
can be kept for another build.
"""

import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
LIBRARY = ROOT / "vendor/scramble-ui"
TARGET = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
WINDOWS = "x86_64-pc-windows-gnullvm"
# What a test may read besides the source: never these.
SOURCE = {".rs", ".toml", ".lock"}
READ = {"tests", "i18n", "data", "assets", "src"}


def built(folder: Path, *words: str) -> list[dict]:
    """The test programs Cargo makes of these packages."""
    target = TARGET / "interface" if folder == LIBRARY else TARGET
    command = ["cargo", "test", "--no-run", "--locked", "--target", WINDOWS, "--target-dir", str(target), *words]
    said = subprocess.run([*command, "--message-format=json-render-diagnostics"], cwd=folder, stdout=subprocess.PIPE, check=True)
    lines = [json.loads(line) for line in said.stdout.splitlines()]
    return [x for x in lines if x.get("reason") == "compiler-artifact" and x.get("executable") and x["profile"]["test"]]


def only_libraries() -> None:
    for folder, target in (ROOT, TARGET), (LIBRARY, TARGET / "interface"):
        said = subprocess.run(["cargo", "metadata", "--format-version=1", "--locked"], cwd=folder, stdout=subprocess.PIPE, check=True)
        ours = [x["name"] for x in json.loads(said.stdout)["packages"] if x["source"] is None]
        for place in [], ["--target", WINDOWS]:
            subprocess.run(["cargo", "clean", "--target-dir", str(target), *place, *packages(*ours)], cwd=folder, check=True)


def packages(*names: str) -> list[str]:
    return [word for name in names for word in ("-p", name)]


def pack(archive: Path, *words: str, files: bytes | None = None) -> None:
    tar = subprocess.Popen(["tar", "cf", "-", *words], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    squeeze = subprocess.Popen(["zstd", "-q", "-f", "-T0", "-6", "--long=31", "-o", str(archive)], stdin=tar.stdout)
    tar.stdout.close()
    tar.stdin.write(files or b"")
    tar.stdin.close()
    assert tar.wait() == 0 and squeeze.wait() == 0, f"{archive} was not packed"


def main() -> None:
    out = Path(sys.argv[1]).resolve()
    programs = out / "tests" / "bin"
    programs.mkdir(parents=True)
    artifacts = built(ROOT, "--workspace", "--features", "prev-app/public-updates,prev-app/mcp")
    # The changed libraries are no part of either workspace.
    artifacts += built(ROOT, *packages("winit", "iced_winit", "wgpu-hal", "iced_wgpu"))
    artifacts += built(LIBRARY, *packages("scramble-ui", "iced_graphics", "iced_widget"))
    entries, jobs = [], []
    for artifact in artifacts:
        folder = Path(artifact["manifest_path"]).parent
        target = artifact["target"]
        name = folder.name if "lib" in target["kind"] else f"{folder.name}-{target['name']}"
        if any(entry["name"] == name for entry in entries):
            name += "-program"
        program = Path(artifact["executable"])
        jobs.append((program, programs / f"{name}.exe"))
        entries.append({
            "name": name, "file": f"{name}.exe", "cwd": str(folder),
            "harness": target["name"] != "crash_note",  # That one runs itself.
            "heavy": program.stat().st_size > 100e6,
        })
    with ThreadPoolExecutor(4) as pool:
        list(pool.map(lambda job: subprocess.run(["llvm-strip", "--strip-all", "-o", job[1], job[0]], check=True), jobs))
    (out / "tests" / "tests.json").write_text(json.dumps(entries, indent=1))
    pack(out / "tests.tar.zst", "-C", str(out), "tests")
    listed = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, stdout=subprocess.PIPE, check=True).stdout.split(b"\0")
    paths = [Path(os.fsdecode(name)) for name in listed if name]
    library = LIBRARY.relative_to(ROOT)
    wanted = [
        ROOT / path for path in paths
        if path.suffix not in SOURCE and READ & set(path.parts)
        and (path.parts[0] != "vendor" or (path.is_relative_to(library) and "vendor" not in path.parts[1:]))
    ]
    wanted.append(ROOT / "tools/scroll-frames.rb")
    names = b"\0".join(os.fsencode(path.relative_to("/")) for path in wanted)
    pack(out / "files.tar.zst", "-C", "/", "-n", "--null", "-T", "-", files=names)
    print(f"{len(entries)} test programs and {len(wanted)} files")


if __name__ == "__main__":
    only_libraries() if sys.argv[1] == "--only-libraries" else main()
