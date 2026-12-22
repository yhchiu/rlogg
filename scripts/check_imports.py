#!/usr/bin/env python3
"""Checks that Windows Server 2012 has every function that a program imports.

usage: check_imports.py PROGRAM.exe
       check_imports.py --update DIRECTORY

The first form compares the import tables of the program with the list in
compat/windows-server-2012.txt, and fails if a function is missing. Windows
does not start a program with a missing import.

The second form writes that list from the system DLLs in a directory, which
have to come from Windows Server 2012.
"""

import struct
import sys
from pathlib import Path

LIST = Path(__file__).resolve().parent.parent / "compat" / "windows-server-2012.txt"


class Image:
    """A 64-bit PE file."""

    EXPORTS, IMPORTS, DELAY_IMPORTS = 0, 1, 13

    def __init__(self, path):
        self.data = data = Path(path).read_bytes()
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        if data[:2] != b"MZ" or data[pe : pe + 4] != b"PE\0\0":
            raise ValueError(f"{path} is not a Windows program")
        sections, optional_size = struct.unpack_from("<2xH12xH", data, pe + 4)
        self.optional = pe + 24
        if struct.unpack_from("<H", data, self.optional)[0] != 0x20B:
            raise ValueError(f"{path} is not a 64-bit program")
        self.sections = [
            struct.unpack_from("<4I", data, self.optional + optional_size + 40 * i + 8)
            for i in range(sections)
        ]

    def offset(self, address):
        for size, start, raw_size, raw in self.sections:
            if start <= address < start + max(size, raw_size):
                return raw + address - start
        raise ValueError(f"address {address:#x} is outside of all sections")

    def directory(self, index):
        return struct.unpack_from("<2I", self.data, self.optional + 112 + 8 * index)

    def text(self, address):
        start = self.offset(address)
        return self.data[start : self.data.index(b"\0", start)].decode("ascii")

    def subsystem_version(self):
        return struct.unpack_from("<2H", self.data, self.optional + 48)

    def exports(self):
        address, _ = self.directory(self.EXPORTS)
        table = struct.unpack_from("<2I2H7I", self.data, self.offset(address))
        count, names = table[7], self.offset(table[9])
        addresses = struct.unpack_from(f"<{count}I", self.data, names)
        return sorted(map(self.text, addresses))

    def imports(self):
        """Yields the DLL and the name or number of every imported function."""
        # Entry size, and the fields with the DLL name and the function list.
        for index, size, dll, functions in (
            (self.IMPORTS, 20, 3, 0),
            (self.DELAY_IMPORTS, 32, 1, 4),
        ):
            address, _ = self.directory(index)
            entry = self.offset(address) if address else None
            while entry:
                fields = struct.unpack_from(f"<{size // 4}I", self.data, entry)
                if not fields[dll]:
                    break
                name = self.text(fields[dll]).lower()
                thunk = self.offset(fields[functions])
                while value := struct.unpack_from("<Q", self.data, thunk)[0]:
                    by_number = value >> 63
                    yield name, f"#{value & 0xFFFF}" if by_number else self.text(value + 2)
                    thunk += 8
                entry += size


def update(directory):
    lines = [
        "# Functions exported by the system DLLs of Windows Server 2012 (6.2.9200).",
        "# Written by scripts/check_imports.py --update. Only DLLs that rlogg uses.",
    ]
    for path in sorted(Path(directory).iterdir(), key=lambda p: p.name.lower()):
        lines += ["", f"[{path.name.lower()}]", *Image(path).exports()]
    LIST.write_text("\n".join(lines) + "\n")


def known_functions():
    known, names = {}, set()
    for line in LIST.read_text().splitlines():
        if line.startswith("["):
            names = known.setdefault(line[1:-1], set())
        elif line and not line.startswith("#"):
            names.add(line)
    return known


def check(program):
    image = Image(program)
    known = known_functions()
    imports = sorted(set(image.imports()))
    errors = [
        f"{dll} has no {name}" if dll in known else f"{dll} is not in {LIST.name} ({name})"
        for dll, name in imports
        if name not in known.get(dll, ())
    ]
    if (version := image.subsystem_version()) > (6, 2):
        errors.append("needs Windows {}.{}".format(*version))
    if errors:
        sys.exit(f"{program} does not start on Windows Server 2012:\n  " + "\n  ".join(errors))
    dlls = len({dll for dll, _ in imports})
    print(f"Windows Server 2012 has all {len(imports)} functions of {dlls} DLLs that {program} imports")


if __name__ == "__main__":
    match sys.argv[1:]:
        case ["--update", directory]:
            update(directory)
        case [program] if not program.startswith("-"):
            check(program)
        case _:
            sys.exit(__doc__)
