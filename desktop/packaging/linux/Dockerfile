# Linux-Paketbau (N10 Task 9): Ubuntu 22.04 = glibc 2.35 als Untergrenze.
# Gebaut und gestartet von desktop/scripts/release-linux.sh (nicht von Hand).
FROM ubuntu:22.04@sha256:f8094bc50f643efc04935a4bc01e4050c7e117cfaefc6653c8215aa876f7762f

# Kanal aus desktop/rust-toolchain.toml (release-linux.sh liest ihn und reicht ihn durch).
ARG RUST_CHANNEL
# appimagetool und Typ-2-Laufzeit, gepinnt in release-linux.sh.
ARG APPIMAGETOOL_URL
ARG APPIMAGETOOL_SHA256
ARG APPIMAGE_RUNTIME_URL
ARG APPIMAGE_RUNTIME_SHA256

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential clang libclang-dev pkg-config libdbus-1-dev libxkbcommon-dev libwayland-dev \
        curl ca-certificates git file dpkg-dev desktop-file-utils \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/usr/local/rustup PATH=/usr/local/cargo/bin:$PATH
RUN test -n "$RUST_CHANNEL" \
    && curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
        | CARGO_HOME=/usr/local/cargo sh -s -- -y --no-modify-path --profile minimal --default-toolchain none \
    && CARGO_HOME=/usr/local/cargo rustup toolchain install "$RUST_CHANNEL" --profile minimal -c rustfmt -c clippy \
    && CARGO_HOME=/usr/local/cargo rustup default "$RUST_CHANNEL" \
    && chmod -R a+rX /usr/local/rustup /usr/local/cargo

RUN test -n "$APPIMAGETOOL_SHA256" && test -n "$APPIMAGE_RUNTIME_SHA256" \
    && mkdir -p /opt/appimage && cd /opt/appimage \
    && curl -fsSL -o appimagetool "$APPIMAGETOOL_URL" \
    && curl -fsSL -o runtime-x86_64 "$APPIMAGE_RUNTIME_URL" \
    && printf '%s  appimagetool\n%s  runtime-x86_64\n' "$APPIMAGETOOL_SHA256" "$APPIMAGE_RUNTIME_SHA256" \
        | sha256sum -c - \
    && chmod 0755 appimagetool

# Registry-Cache auf dem Volume (/build), damit Folgebuilds nicht neu laden.
ENV CARGO_HOME=/build/cargo-home CARGO_TARGET_DIR=/build/target
