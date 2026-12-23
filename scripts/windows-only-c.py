"""Cuts every branch for another system out of the PDF engine's C.

Run it after bringing in a newer MuPDF. The compiled result must stay the same,
byte for byte: build `mupdf-sys` before and after, and compare the .o files.

    python3 scripts/windows-only-c.py
"""

import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent / "vendor" / "mupdf-sys"

# What the compiler never defines here. MEMENTO is MuPDF's own search for leaks.
NEVER = ["__APPLE__", "__APPLE_CC__", "__MACH__", "macintosh", "THINK_C", "__MWERKS__", "__SC__", "__MRC__", "MACOS", "TARGET_OS_MAC", "TARGET_OS_IPHONE", "FT_MACINTOSH", "HAVE_CORETEXT", "__linux__", "__linux", "linux", "__unix__", "__unix", "unix", "__ANDROID__", "ANDROID", "__EMSCRIPTEN__", "__wasm__", "__CYGWIN__", "__CYGWIN32__", "__sun", "__sun__", "sun", "__SUNPRO_C", "__SUNPRO_CC", "__hpux", "_HPUX_SOURCE", "__sgi", "__sgi__", "sgi", "_AIX", "_SVR4", "SVR4", "__svr4__", "__SVR4", "__FreeBSD__", "__NetBSD__", "__OpenBSD__", "__DragonFly__", "BSD", "__bsdi__", "__QNX__", "__QNXNTO__", "__HAIKU__", "_BEOS_", "__BEOS__", "AMIGA", "RISCOS", "__riscos__", "VMS", "__VMS", "vms", "__VMS_VER", "MSDOS", "__MSDOS__", "__DJGPP__", "__GO32__", "OS2", "__OS2__", "__EMX__", "__BORLANDC__", "BORLANDC", "__TURBOC__", "__WATCOMC__", "_WIN32_WCE", "WIN16", "WINDOWSCE", "__TANDEM", "__50SERIES", "__370__", "__MVS__", "TOPS20", "sparc", "__sparc", "__sparc__", "__arm__", "__arm", "armcc", "__ARMCC__", "__ARMCC_VERSION", "__CC_ARM", "__aarch64__", "__ARM_NEON__", "__ARM_NEON", "__ARM_FEATURE_CRC32", "ARMCRC32", "__s390__", "__s390x__", "__powerpc__", "__ppc__", "__mips__", "__riscv", "__alpha__", "__ia64", "mc68000", "__mc68000__", "__TI_COMPILER_VERSION__", "__ghs__", "__IBMC__", "__IBMCPP__", "__xlC__", "__xlc__", "__DECC", "__DECCXX", "__COMO__", "__ICCARM__", "HAVE_MMAP", "HAVE_GETPAGESIZE", "MEMENTO"]
ALWAYS = ["_WIN32=1", "_WIN64=1", "MUTEX_pthread=0"]


def main() -> None:
    known = [f"-U{name}" for name in NEVER] + [f"-D{name}" for name in ALWAYS]
    for path in sorted(ROOT.rglob("*")):
        if path.suffix not in {".c", ".h", ".cc", ".hh"}:
            continue
        before = path.read_bytes()
        done = subprocess.run(["unifdef", *known, str(path)], capture_output=True, check=False)
        if done.returncode == 1 and done.stdout != before:
            path.write_bytes(done.stdout)
            print(f"{before.count(b'\n') - done.stdout.count(b'\n'):6} lines  {path.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
