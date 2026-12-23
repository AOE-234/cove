"""Cuts out of the PDF engine's C every branch the compiler never enters.

A mark goes before each `#if` and into each of its branches. The compiler's own
preprocessor then tells, for every file it builds, which marks it met. A branch
always taken stays without its `#if`; one never taken goes. Guards against
reading a header twice, and defaults (`#ifndef X`, `#define X`), stay.

    python3 scripts/unread-c.py COMMANDS     only counts
    python3 scripts/unread-c.py COMMANDS cut

COMMANDS holds one JSON line for each compile: folder, compiler, arguments. The
compiled result must stay the same, byte for byte: build `mupdf-sys` before and
after, and compare the .o files and bindings.rs.
"""

import collections
import json
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "vendor" / "mupdf-sys"
DIRECTIVE = re.compile(r"\s*(?:/\*.*?\*/\s*)*#\s*(\w+)\s*(.*)", re.DOTALL)
KINDS = {"if", "ifdef", "ifndef", "elif", "else", "endif"}
MARK = "COVE_MARK"


@dataclass
class Branch:
    first: int  # the lines of its directive, and then those of its body
    body: int
    end: int = 0
    kind: str = ""
    mark: int = 0
    inside: list["Chain"] = field(default_factory=list)


@dataclass
class Chain:
    mark: int
    branches: list[Branch] = field(default_factory=list)
    last: int = 0  # the line after `#endif`


def logical_lines(text: str) -> list[tuple[int, int]]:
    """The first and past-the-last physical line of each line as C sees it."""
    lines, start, line, i, n = [], 0, 0, 0, len(text)
    state = ""
    while i < n:
        two = text[i : i + 2]
        c = text[i]
        if c == "\\" and i + 1 < n:
            if text[i + 1] == "\n":
                line += 1
            i += 2
            continue
        if state == "/*":
            if two == "*/":
                state = ""
                i += 2
                continue
        elif state in ("'", '"'):
            if c == state or c == "\n":
                state = ""
        elif state == "" and two in ("/*", "//"):
            state = two
            i += 2
            continue
        elif state == "" and c in "'\"":
            state = c
        if c == "\n":
            line += 1
            if state != "/*":
                state = ""
                lines.append((start, line))
                start = line
        i += 1
    if start < line or not text.endswith("\n"):
        lines.append((start, line + 1))
    return lines


def chains(path: Path, marks: list[Path]) -> tuple[list[str], list[Chain]]:
    text = path.read_bytes().decode("latin-1")
    lines = text.split("\n")
    top: list[Chain] = []
    stack: list[Chain] = []
    for first, past in logical_lines(text):
        found = DIRECTIVE.match("\n".join(lines[first:past]))
        if not found or found[1] not in KINDS:
            continue
        kind = found[1]
        if kind in ("if", "ifdef", "ifndef"):
            marks.append(path)
            chain = Chain(len(marks) - 1)
            (stack[-1].branches[-1].inside if stack else top).append(chain)
            stack.append(chain)
        else:
            stack[-1].branches[-1].end = first
        if kind == "endif":
            stack.pop().last = past
        else:
            marks.append(path)
            stack[-1].branches.append(Branch(first, past, kind=kind, mark=len(marks) - 1))
    assert not stack, path
    return lines, top


def all_chains(found: list[Chain]) -> list[Chain]:
    return [c for chain in found for c in [chain, *all_chains([x for b in chain.branches for x in b.inside])]]


def marked(lines: list[str], found: list[Chain], dropped: set[int]) -> str:
    before = collections.defaultdict(list)
    for chain in all_chains(found):
        before[chain.branches[0].first].append(chain.mark)
        for branch in chain.branches:
            before[branch.body].insert(0, branch.mark)
    out = []
    for number, line in enumerate(lines):
        out += [f"#pragma {MARK} {mark}" for mark in before[number] if mark not in dropped]
        out.append(line)
    return "\n".join(out)


def guard(lines: list[str], chain: Chain) -> bool:
    branch = chain.branches[0]
    name = DIRECTIVE.match("\n".join(lines[branch.first : branch.body]))
    if not name or not lines[branch.body : branch.end]:
        return False
    asked = re.match(r"(?:!\s*defined\s*\(?\s*)?(\w+)", name[2])
    for line in lines[branch.body : branch.end]:
        first = DIRECTIVE.match(line)
        if first:
            return bool(asked and first[1] == "define" and first[2].split("(")[0].split()[:1] == [asked[1]])
    return False


def kept(lines: list[str], start: int, end: int, inside: list[Chain], met: collections.Counter) -> list[str]:
    out: list[str] = []
    at = start
    for chain in inside:
        out += lines[at : chain.branches[0].first]
        at = chain.last
        asked = met[chain.mark]
        taken = [b for b in chain.branches if met[b.mark]]
        whole = lambda b: kept(lines, b.body, b.end, b.inside, met)
        if not asked or guard(lines, chain):
            taken = chain.branches
        elif not taken:
            continue
        elif len(taken) == 1 and met[taken[0].mark] == asked:
            out += whole(taken[0])
            continue
        for place, branch in enumerate(taken):
            head = lines[branch.first : branch.body]
            if place == 0 and branch.kind == "elif":
                head[0] = re.sub(r"#(\s*)elif", r"#\1if", head[0], count=1)
            assert place or branch.kind != "else", head
            out += head + whole(branch)
        last = taken[-1].end if taken[-1] is chain.branches[-1] else chain.branches[-1].end
        out += lines[last : chain.last]
    return out + lines[at:end]


def main() -> None:
    commands = [json.loads(line) for line in Path(sys.argv[1]).read_text().splitlines()]
    commands = [c for c in commands if "-" not in c[2]]
    files = [p for p in sorted(ROOT.rglob("*")) if p.suffix in {".c", ".h", ".cc", ".hh"}]
    marks: list[Path] = []
    read = {path: chains(path, marks) for path in files}
    with tempfile.TemporaryDirectory() as folder:
        copy = Path(folder) / "mupdf-sys"
        shutil.copytree(ROOT, copy)
        dropped: set[int] = set()
        for path in files:
            (copy / path.relative_to(ROOT)).write_bytes(marked(*read[path], dropped).encode("latin-1"))
        (copy / "all.h").write_text('#include "mupdf/fitz.h"\n#include "mupdf/pdf.h"\n#include "mupdf/ucdn.h"\n')

        def meet(job: tuple[str, list[str]]) -> tuple[collections.Counter, str]:
            which, words = job
            words = [w for w in words if w != "-c"]
            if "-o" in words:
                del words[words.index("-o") : words.index("-o") + 2]
            words = [w for w in words if w not in ("-MD", "-MMD")]
            done = subprocess.run([f"x86_64-w64-mingw32-{which}", "-E", *words], cwd=copy, capture_output=True, check=False)
            met = collections.Counter(int(m) for m in re.findall(rb"#pragma " + MARK.encode() + rb" (\d+)", done.stdout))
            return met, done.stderr.decode() if done.returncode else ""

        jobs = [(which, words) for _, which, words in commands]
        jobs += [("clang", ["-x", "c", "-Imupdf/include", level, "all.h"]) for level in ("-O0", "-O2")]
        jobs += [(which, [*words, "-O0"]) for which, words in jobs[: len(commands)]]
        met: collections.Counter = collections.Counter()
        wrong = set()
        with ThreadPoolExecutor(12) as pool:
            for count, error in pool.map(meet, jobs):
                met += count
                if error:
                    wrong.add(error[:400])
    print(len(files), "files,", len(marks), "marks,", len(jobs), "runs,", len(wrong), "went wrong")
    for error in wrong:
        print(error)
    gone = 0
    for path in files:
        lines, found = read[path]
        now = kept(lines, 0, len(lines), found, met)
        if len(now) != len(lines):
            gone += len(lines) - len(now)
            if len(lines) - len(now) > 400:
                print(f"{len(lines) - len(now):6} of {len(lines):6}  {path.relative_to(ROOT)}")
            if sys.argv[2:] == ["cut"] and not wrong:
                path.write_bytes("\n".join(now).encode("latin-1"))
    print(gone, "lines never compiled")


if __name__ == "__main__":
    main()
