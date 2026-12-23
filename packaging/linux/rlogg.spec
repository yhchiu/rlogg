Name: rlogg
Version: %{version}
Release: 1
Summary: Fast explorer for very large log files
License: GPL-3.0-only
URL: https://github.com/yhchiu/rlogg
BuildArch: x86_64

# The program is finished. rpmbuild only finds out which libraries it needs.
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
# Every supported system can unpack gzip.
%global _binary_payload w9.gzdio

%description
rlogg opens log files of many gigabytes at once, searches them with regular
expressions and follows them while they grow.

%install
cp -a %{payload}/usr %{buildroot}/

%files
%license /usr/share/doc/rlogg/copyright
/usr/bin/rlogg
/usr/share/applications/rlogg.desktop
/usr/share/icons/hicolor/scalable/apps/rlogg.svg
