"""Runs the test programs listed in tests.json and writes what each said.

Each program runs from the folder Cargo would run it from, with a time limit.
Programs that need the machine to themselves run last, one at a time. When a program
runs out of time or stops dead, the tests it had not finished run again one by one, so
each has its own answer and its own words.
"""

import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

LIMIT = 1200
LIMIT_ONE = 120
ONLY_FAILED = 101  # What a test program ends with when tests failed and nothing worse happened.


def one_by_one(program: str, entry: dict, env: dict[str, str], said: str, log: Path) -> str:
    """Runs what the program had not finished, each test by itself."""
    listed = subprocess.run([program, "--list"], cwd=entry["cwd"], env=env, capture_output=True, timeout=60, check=False)
    every = re.findall(r"^(\S+): test$", listed.stdout.decode("utf-8", "replace"), re.MULTILINE)
    done = set(re.findall(r"^test (\S+)(?: - .*)? \.\.\. (?:ok|ignored)", said, re.MULTILINE))
    left = [name for name in every if name not in done]
    print(f"{entry['name']}: {len(left)} of {len(every)} tests run again by themselves", flush=True)

    def single(name: str) -> str:
        words = [program, "--exact", name, "--nocapture", "--test-threads", "1"]
        try:
            ran = subprocess.run(words, cwd=entry["cwd"], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=LIMIT_ONE, check=False)
            text, code = ran.stdout.decode("utf-8", "replace"), ran.returncode
        except subprocess.TimeoutExpired as error:
            text, code = (error.stdout or b"").decode("utf-8", "replace"), "timed out"
        verdict = "ignored" if " 1 ignored" in text else "ok" if code == 0 else "FAILED"
        return f"\n---- {name}, by itself: {code} ----\n{text}\ntest {name} ... {verdict}\n"

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        again = "".join(pool.map(single, left))
    kept = "".join(f"test {name} ... ok\n" for name in done)
    counts = {word: len(re.findall(rf"^test \S+ \.\.\. {word}", kept + again, re.MULTILINE)) for word in ("ok", "FAILED", "ignored")}
    # Counted once, below, and not where each says so itself as well.
    again = again.replace("test result: ", "by itself: ")
    text = f"{kept}{again}\ntest result: again. {counts['ok']} passed; {counts['FAILED']} failed; {counts['ignored']} ignored\n"
    log.write_text(text, "utf-8")
    log.with_suffix(".first.txt").write_text(said, "utf-8")
    return text


def named(names: list[str], entry: dict, root: Path) -> dict | None:
    """The program with only the tests whose name holds one of `names`, or nothing."""
    if not entry["harness"]:
        return entry if any(name in entry["name"] for name in names) else None
    program = str((root / "bin" / entry["file"]).resolve())
    listed = subprocess.run([program, "--list"], cwd=entry["cwd"], capture_output=True, timeout=60, check=False)
    every = re.findall(r"^(\S+): test$", listed.stdout.decode("utf-8", "replace"), re.MULTILINE)
    return entry | {"names": names} if any(name in test for name in names for test in every) else None


def run(entry: dict, root: Path, out: Path, threads: int) -> dict:
    program = (root / "bin" / entry["file"]).resolve()
    args = [str(program)]
    if entry["harness"]:
        # Windows' own stand-in for a graphics card (d3d10warp.dll) now and then crashes when one
        # program draws with several engines at once. Cove has one, so its tests take turns.
        args += [*entry.get("names", []), "--test-threads", "1" if "gpu" in entry["name"] else str(threads)]
        if os.environ.get("COVE_IGNORED"):  # The long ones and those that touch the PC.
            args.append("--ignored")
    env = dict(os.environ, CARGO_MANIFEST_DIR=entry["cwd"], RUST_BACKTRACE="1")
    began = time.time()
    log = out / f"{entry['name']}.txt"
    with log.open("wb") as file:
        try:
            code = subprocess.run(
                args,
                cwd=entry["cwd"],
                env=env,
                stdout=file,
                stderr=subprocess.STDOUT,
                timeout=LIMIT,
                check=False,
            ).returncode
        except subprocess.TimeoutExpired:
            code = "timed out"
        except OSError as error:
            code = f"did not start: {error}"
    text = log.read_text("utf-8", "replace")
    if entry["harness"] and "names" not in entry and code != 0 and not re.search(r"^test result: ", text, re.MULTILINE):
        text = one_by_one(str(program), entry, env, text, log)
    counts = re.findall(r"test result: \w+\. (\d+) passed; (\d+) failed; (\d+) ignored", text)
    failed = set(re.findall(r"^test (\S+)(?: - .*)? \.\.\. FAILED", text, re.MULTILINE))
    # A stick has no links, permissions or tags for these to be about.
    words = re.findall(r"^---- (\S+) stdout ----\n(.*?)(?=^---- |^failures:|\Z)", text, re.MULTILINE | re.DOTALL)
    lacking = sorted(failed & {name for name, said in words if "which this drive may lack" in said})
    failed = sorted(failed - set(lacking))
    unfinished = sorted(
        set(re.findall(r"^test (\S+) has been running", text, re.MULTILINE))
        - set(re.findall(r"^test (\S+) \.\.\. (?:ok|FAILED)", text, re.MULTILINE))
    )
    return {
        "name": entry["name"],
        "code": code,
        "seconds": round(time.time() - began, 1),
        "passed": sum(int(c[0]) for c in counts) or (1 if code == 0 and not entry["harness"] else 0),
        "failed": failed or ([entry["name"]] if code not in (0, ONLY_FAILED if lacking else 0) else []),
        "lacking": lacking,
        "ignored": sum(int(c[2]) for c in counts),
        "unfinished": unfinished,
    }


def main() -> int:
    root, out = Path(sys.argv[1]), Path(sys.argv[2])
    only = sys.argv[3] if len(sys.argv) > 3 else ""
    out.mkdir(parents=True, exist_ok=True)
    entries = [e for e in json.loads((root / "tests.json").read_text()) if re.search(only, e["name"])]
    for entry in entries:
        os.makedirs(entry["cwd"], exist_ok=True)
    if len(sys.argv) > 4:
        parts = {"pdf": r"prev-pdf(?!-ui)", "ui": r"prev-app-ui_invariants"}
        fits = next((part for part in parts if part == sys.argv[4]), None)
        entries = [e for e in entries if next((part for part, name in parts.items() if re.match(name, e["name"])), None) == fits]
    if len(sys.argv) > 5 and sys.argv[5]:
        entries = [found for e in entries if (found := named(sys.argv[5].split("|"), e, root))]
    cores = os.cpu_count() or 4
    small = [e for e in entries if not e["heavy"]]
    heavy = [e for e in entries if e["heavy"]]
    results = []
    with concurrent.futures.ThreadPoolExecutor(cores) as pool:
        for result in pool.map(lambda e: run(e, root, out, 2), small):
            results.append(result)
            print(f"{result['name']}: {result['passed']} passed, {len(result['failed'])} failed", flush=True)
    for entry in heavy:
        result = run(entry, root, out, cores)
        results.append(result)
        print(
            f"{result['name']}: {result['passed']} passed, {len(result['failed'])} failed, {result['seconds']} s, {result['code']}",
            flush=True,
        )
    # What `gpu_compiled` had to compile, for vendor/wgpu-hal/src/dx12, and pictures drawn otherwise than before.
    temporary = Path(tempfile.gettempdir())
    for kept in [temporary / "compiled.bin", *temporary.glob("*-cream.png"), *temporary.glob("*-espresso.png")]:
        if kept.exists():
            shutil.copy(kept, out)
    (out / "summary.json").write_text(json.dumps(results, indent=1))
    passed = sum(r["passed"] for r in results)
    failures = [(r["name"], t) for r in results for t in r["failed"]]
    lines = [f"{passed} passed, {len(failures)} failed, {sum(r['ignored'] for r in results)} ignored in {len(results)} programs"]
    lines += [f"FAILED {program}: {test}" for program, test in failures]
    lines += [f"NOT POSSIBLE ON THIS DRIVE {r['name']}: {t}" for r in results for t in r["lacking"]]
    lines += [f"UNFINISHED {r['name']}: {t}" for r in results for t in r["unfinished"]]
    print("\n".join(lines))
    (out / "summary.txt").write_text("\n".join(lines) + "\n", "utf-8")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
