# Releases with installers

## Goal

The [releases page](https://github.com/yhchiu/rlogg/releases) offers an installer and a version that needs no
installation for Windows, Linux and macOS, in the same way as [acalc](https://github.com/yhchiu/acalc/releases).

## Requirements

1. A release has these files, with `VERSION` in every name:

   | System | Installer | Without installation |
   | ------ | --------- | -------------------- |
   | Windows | `rlogg-VERSION-windows-x86_64-setup.exe` | `rlogg-VERSION-windows-x86_64.exe` |
   | macOS | `rlogg-VERSION-macos-universal2.dmg` | `rlogg-VERSION-macos-universal2.app.zip` |
   | Debian, Ubuntu | `rlogg-VERSION-linux-amd64.deb` | `rlogg-VERSION-linux-x86_64.tar.gz` |
   | Fedora, RHEL | `rlogg-VERSION-linux-x86_64.rpm` | the same archive |

   `SHA256SUMS.txt` has their checksums.
2. The installer for Windows also runs on Windows Server 2012, and needs no administrator.
3. The Linux programs run with glibc 2.27 and later.
4. The macOS programs run on macOS 11 and later, on Apple silicon and Intel.
5. Installed versions are offered for opening log files, but do not become the default program for them.
6. Pushing the tag `vVERSION` publishes the release, but only after every package was installed, started and
   removed in a test. Nothing else publishes.
7. rlogg is under the GPL, version 3, and shows its licence and those of the libraries in it.

## Limits

- The programs are not signed with a certificate, so Windows and macOS warn about them.
- The macOS job runs only for `master` and for version tags.
- Not planned for this effort: package repositories, automatic updates, ARM builds for Windows and Linux.

## Tasks

Each file in `issues/` is one commit-sized task.
