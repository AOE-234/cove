"""Runs pdftk's own Java program, which sits beside this file."""

import subprocess
import sys
from pathlib import Path

jar = Path(__file__).with_name("pdftk-all.jar")
sys.exit(subprocess.run(["java", "-Dfile.encoding=UTF-8", "-Dstdout.encoding=UTF-8", "-jar", str(jar), *sys.argv[1:]], check=False).returncode)
