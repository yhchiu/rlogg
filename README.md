# rlogg

A fast explorer for very large log files, written in Rust and inspired by
[klogg](https://github.com/variar/klogg). It opens files of many gigabytes at once, searches them with regular
expressions, and uses little memory and processor time.

![The main view, the search bar and the filtered view](docs/images/screenshot.png)

- **Main view and filtered view**: search the whole file and see only the matching lines below, with their
  numbers. Click a match to see it in its context.
- **Search**: regular expressions or plain text, boolean combinations such as `"open" and not ("eth0" or "eth1")`,
  inverted matches, a history and saved searches. Results appear while the search runs.
- **Follow** growing files. Truncated, replaced and rotated files are noticed, and an active search goes on with
  the new lines.
- **Marks, highlighters and an overview** beside the text that shows where matches and marks lie in the file.
- **Tabs and sessions**: the open files, positions, marks and searches come back at the next start.
- **Encodings**: UTF-8, UTF-16 and legacy encodings such as Big5, GB18030 and Shift_JIS are detected.
- **Compressed files**: gzip, bzip2, xz and zstd are unpacked to a temporary file.
- **Light and dark theme**, and terminal colour codes can be hidden.

## Installation

Download a file from the **[latest release](https://github.com/yhchiu/rlogg/releases/latest)**. `VERSION` stands for
its number.

| System | Installer | Without installation |
| ------ | --------- | -------------------- |
| Windows 8, Windows Server 2012 or later, 64-bit | Run `rlogg-VERSION-windows-x86_64-setup.exe`. | Run `rlogg-VERSION-windows-x86_64.exe`. |
| macOS 11 or later, Apple silicon or Intel | Open the `.dmg` file and drag rlogg to Applications. | Unpack the `.app.zip` file and open rlogg. |
| Ubuntu 18.04, Debian 12 or later | `sudo apt install ./rlogg-VERSION-linux-amd64.deb` | Unpack the `.tar.gz` file and run `rlogg` in it. |
| Fedora, RHEL 8 or later | `sudo dnf install ./rlogg-VERSION-linux-x86_64.rpm` | Use the same `.tar.gz` file. |

The programs are not signed with a certificate, so the system warns about them at the first start:

- On Windows, choose **More info**, then **Run anyway**.
- On macOS, try to open rlogg once, then choose **Open Anyway** in System Settings under Privacy & Security.

The macOS version has only had automatic tests, on a Mac with Apple silicon: both downloads start and open a file.
Nobody has worked with it on a Mac yet, so please [report problems](https://github.com/yhchiu/rlogg/issues).

`SHA256SUMS.txt` in the release has the checksums of all files.

The setup program for Windows installs rlogg for the current user and needs no administrator, runtime libraries or
graphics driver. On Linux, rlogg needs X11 or XWayland. The packages list rlogg under "Open with" for log and text
files, but do not make it the default program. To update, close rlogg and install the new version. Uninstalling keeps
the settings.

On Windows, files are never held open while nothing is read, so rlogg does not stand in the way of programs that
rename or delete their logs.

## Use

    rlogg [--settings FILE] [FILE]...

Files can also be dropped on the window.

| Key | Action |
| --- | ------ |
| `Ctrl+Shift+F` | Search in the whole file |
| `Ctrl+F` or `/`, then `F3` or `n`, `Shift+F3` or `N` | Quick find, next, previous |
| `Ctrl+G` | Go to a line |
| `Ctrl+T` or `f` | Follow the end of the file |
| `Ctrl+M` or `m`, or a click beside the line number | Mark lines |
| `F2` or `]`, `Shift+F2` or `[` | Next and previous mark |
| `Ctrl+C`, `Ctrl+S`, `Ctrl+Shift+S` | Copy, save the filtered lines, save the selected lines |
| `j`, `k`, `h`, `l`, `g`, `G` | Move as in vi |
| `Ctrl+Mouse wheel` | Zoom |

On macOS, use Command instead of Ctrl.

The settings are in `rlogg/rlogg.toml` in the configuration directory of the user: `%APPDATA%` on Windows,
`~/.config` on Linux and `~/Library/Application Support` on macOS. If there is a file `rlogg.toml` beside the
program, rlogg uses that one instead, which makes it portable.

## Performance

Measured with the whole program and a log file of 4 GiB with 47 million lines, on a virtual machine with 4 cores,
with the file in the page cache. Memory is the largest resident set of the process.

| Step | Processor time | Memory |
| ---- | -------------- | ------ |
| Open and index the file | 0.7 s | 21 MiB |
| Search for `ERROR`, 47,544 matches | 1.3 s | 25 MiB |
| Idle for 10 seconds, with the file open | 0.0 s | |
| Follow 2,000 new lines per second for 10 seconds, with an active search | 0.1 s | |

glogg 1.1.4, from which klogg descends, took 4.7 s of processor time and 141 MiB to open the same file on the same
machine. klogg itself was not measured.

The line index takes 8 bytes for every 64 KiB of the file, however many lines there are. The design is explained in
[docs/adr](docs/adr). To repeat the measurements of the core on your machine:

    cargo run --release -p rlogg-core --example bench -- generate big.log 4
    cargo run --release -p rlogg-core --example bench -- run big.log ERROR 'error.*timeout'

## Limits

- Lines are displayed up to 64 KiB and searched up to 16 MiB. Copying and saving use the whole line.
- zip and 7z archives cannot be opened.
- The user interface is in English.

## Building

Rust is installed by [rustup](https://rustup.rs) in the version that `rust-toolchain.toml` names. FLTK is built from
source, which takes a C++ compiler, CMake and Ninja. On Debian and Ubuntu, install its libraries first:

    sudo apt-get install cmake ninja-build g++ libx11-dev libxext-dev libxft-dev libxinerama-dev \
        libxcursor-dev libxrender-dev libxfixes-dev libpango1.0-dev libgl1-mesa-dev libglu1-mesa-dev

Then:

    cargo build --release
    cargo test --workspace
    scripts/e2e.sh target/release/rlogg     # needs xvfb, openbox, xdotool and xclip

A build with the usual Windows targets of Rust needs Windows 10. The released program is built on Linux with
mingw-w64 for older versions as well:

    scripts/build-windows.sh

This also checks that Windows Server 2012 has every system function that the program imports. See
[ADR 3](docs/adr/0003-windows-server-2012-target.md).

[Releasing](docs/releasing.md) explains how the packages are made.

## Licence

Copyright (C) Yu-Hsiung Chiu

rlogg is free software under the [GNU General Public License, version 3](LICENSE). It is based in part on the work of
the [FLTK project](https://www.fltk.org). [NOTICES.txt](NOTICES.txt) has the licences of the libraries that are part of
the program. Both texts are also in the program, under Help > Licences.
