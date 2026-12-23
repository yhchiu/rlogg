# Builds the Linux program against old libraries, see docs/adr/0004. The Rust
# compiler and the crates come from the host, see scripts/build-linux.sh.
FROM ubuntu:18.04@sha256:152dc042452c496007f07ca9127571cb9c29697f42acbfad72324b2bb2e43c98
RUN apt-get update -qq && apt-get install -y -qq --no-install-recommends \
    g++ ninja-build pkg-config libx11-dev libxext-dev libxft-dev libxinerama-dev \
    libxcursor-dev libxrender-dev libxfixes-dev libpango1.0-dev
# FLTK needs a newer CMake than Ubuntu 18.04 has.
ADD --checksum=sha256:3cb3dd247b6a1de2d0f4b20c6fd4326c9024e894cebc9dc8699758887e566ca7 \
    https://github.com/Kitware/CMake/releases/download/v3.31.10/cmake-3.31.10-linux-x86_64.tar.gz /opt/cmake.tar.gz
RUN mkdir /opt/cmake && tar -xzf /opt/cmake.tar.gz -C /opt/cmake --strip-components=1 && rm /opt/cmake.tar.gz
ENV PATH=/rust/bin:/opt/cmake/bin:/usr/bin:/bin CARGO_HOME=/cargo
