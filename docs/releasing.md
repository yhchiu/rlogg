# Releasing

The [CI workflow](../.github/workflows/ci.yml) builds and tests all packages, and publishes them when a version tag is
pushed.

1. Set `version` in [Cargo.toml](../Cargo.toml) to three numbers, for example `1.2.3`, and run `cargo check`, which
   updates `Cargo.lock`.
2. Commit both files and push them to `master`. Wait until all jobs have passed. The macOS packages are built only for
   `master` and for version tags.
3. Push the tag:

       git tag "v$(scripts/version.py)"
       git push origin "v$(scripts/version.py)"

The tag has to match the version. The workflow builds and tests everything once more, and then creates the
[release](https://github.com/yhchiu/rlogg/releases) with the packages, their checksums and a list of the changes. The
text above that list comes from [packaging/release-notes.md](../packaging/release-notes.md). A failed job leaves no
release behind.

## Building the packages by hand

The packages are written to `dist/`.

| System | Commands | Needs |
| ------ | -------- | ----- |
| Linux | `scripts/build-linux.sh`, `scripts/package-linux.sh` | Docker, dpkg, rpm, desktop-file-utils |
| Windows | `scripts/build-windows.sh`, `scripts/package-windows.sh` | Linux with mingw-w64, CMake, Ninja, NSIS |
| macOS | `scripts/package-macos.sh` | a Mac with the Xcode command line tools, CMake, Ninja |

All of them need Python 3.11. These scripts test the packages:

- `scripts/test-linux-packages.sh ubuntu:18.04 fedora:latest` installs them in containers.
- `scripts/test-windows-setup.ps1` installs and uninstalls rlogg on the computer that runs it.
- `scripts/test-macos-packages.sh` starts the app from the disk image and from the archive.
