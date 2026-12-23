#!/usr/bin/env python3
"""Writes NOTICES.txt, the licences of the libraries that are part of rlogg.

usage: scripts/notices.py          write the file
       scripts/notices.py --check  fail if the file is out of date

The program shows this file in Help > Licences.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "NOTICES.txt"
TARGETS = [
    "x86_64-unknown-linux-gnu",
    "x86_64-win7-windows-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
]
RULE = "=" * 78
MIT = """\
Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""


def cargo(*arguments):
    command = ["cargo", *arguments, "--locked"]
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, text=True).stdout


def crates():
    """Yields the name, licence expression and directory of each linked crate."""
    linked = set()
    for target in TARGETS:
        tree = cargo("tree", "-p", "rlogg", "-e", "normal,no-proc-macro", "--target", target,
                     "--prefix", "none", "--format", "{p}")
        linked |= {tuple(line.split()[:2]) for line in tree.splitlines()}
    packages = json.loads(cargo("metadata", "--format-version", "1"))["packages"]
    for package in sorted(packages, key=lambda p: p["name"]):
        # Our own crates have no source.
        if package["source"] and (package["name"], "v" + package["version"]) in linked:
            yield package["name"], package["license"], Path(package["manifest_path"]).parent


def licence_files(expression, directory):
    """Picks the files of the MIT licence where there is a choice."""
    names = {
        f.name.lower(): f
        for f in sorted(directory.iterdir())
        if re.match(r"licen[cs]e", f.name, re.I) and "apache" not in f.name.lower()
    }
    mit = [f for name, f in names.items() if "mit" in name]
    if not mit or " AND " in expression:
        return list(names.values())
    return mit + [f for name, f in names.items() if "third-party" in name]


def words(text):
    return " ".join(text.split())


def between(path, start, end):
    text = path.read_text(encoding="utf-8")
    text = text[text.index(start) :]
    return text[: text.index(end)] if end else text


def comment(path):
    """The text of the first C comment of a file."""
    text = between(path, "/*", "*/")
    return "\n".join(re.sub(r"^\s*/?\*+ ?", "", line) for line in text.splitlines())


def notices():
    mit, others = [], {}
    fltk = None
    for name, expression, directory in crates():
        if name == "fltk-sys":
            fltk = directory / "cfltk/fltk"
        files = licence_files(expression, directory)
        if not files:
            sys.exit(f"{name} ({expression}) has no licence file")
        for file in files:
            text = file.read_text(encoding="utf-8").strip()
            head, found, _ = text.partition("Permission is hereby granted")
            if found and words(text).endswith(words(MIT)):
                lines = [line.strip() for line in head.splitlines()]
                mit.append((name, [line for line in lines if re.match("copyright", line, re.I)]))
            else:
                others.setdefault(text, []).append(name)
    mit.append(("Rust standard library", ["Copyright (c) The Rust Project Contributors"]))

    yield "FLTK", (
        "rlogg is based in part on the work of the FLTK project (https://www.fltk.org).\n\n"
        "FLTK is provided under the GNU Library General Public License, version 2, with\n"
        "exceptions that allow linking it statically: https://www.fltk.org/COPYING.php"
    )
    yield "Character tables in FLTK", between(fltk / "src/xutf8/COPYING", "Copyright (c) 1999", None)
    yield "JPEG library in FLTK", between(fltk / "jpeg/README", "In legalese:", "\nREFERENCES")
    yield "PNG library in FLTK", (fltk / "png/LICENSE").read_text(encoding="utf-8")
    yield "zlib in FLTK", comment(fltk / "zlib/zlib.h")
    yield "NanoSVG in FLTK", comment(fltk / "nanosvg/nanosvg.h")
    yield "MinGW-w64 runtime (Windows only)", (ROOT / "packaging/windows/mingw-w64-licence.txt").read_text()
    for text, names in others.items():
        yield ", ".join(names), text
    names = "\n".join(
        f"{name}:" + "".join(f"\n    {line}" for line in lines or ["(no copyright line)"])
        for name, lines in mit
    )
    yield "Software under the MIT licence", f"{names}\n\n{MIT}"


def main():
    parts = ["rlogg contains software from other projects. These are their licences."]
    for title, text in notices():
        lines = "\n".join(line.rstrip() for line in text.strip("\n").splitlines())
        parts.append(f"{RULE}\n{title}\n{RULE}\n\n{lines.rstrip()}")
    text = "\n\n".join(parts) + "\n"
    match sys.argv[1:]:
        case []:
            OUTPUT.write_text(text, encoding="utf-8")
        case ["--check"]:
            if not OUTPUT.exists() or OUTPUT.read_text(encoding="utf-8") != text:
                sys.exit(f"{OUTPUT.name} is out of date, run scripts/notices.py")
        case _:
            sys.exit(__doc__)


if __name__ == "__main__":
    main()
