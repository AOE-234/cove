"""Runs the real pdftotext, asking it to end lines as it does on a Mac."""

import os
import shutil
import subprocess
import sys

here = os.path.dirname(os.path.abspath(__file__))
rest = [p for p in os.environ["PATH"].split(os.pathsep) if os.path.normcase(p) != os.path.normcase(here)]
real = shutil.which("pdftotext", path=os.pathsep.join(rest))
if not real:
    sys.exit("pdftotext is not installed")
sys.exit(subprocess.run([real, "-eol", "unix", *sys.argv[1:]], check=False).returncode)
