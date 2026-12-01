# Kwant server: React UI embedded in a single Rust binary.
# AI CLIs are optional: --build-arg KWNT_CLIS=claude,codex,grok (any subset; default none).
# With Compose: KWNT_CLIS=claude,codex docker compose up -d --build
# Needs BuildKit (the default in Docker 23+ and Compose v2). The last stage builds kwnt from source;
# the `prebuilt` stage is the published ghcr.io image, made from the release's own binaries
# (dist/docker/<amd64|arm64>/kwnt, unpacked from kwnt-linux-<arch>.tar.gz by the workflow).
FROM node:20-bookworm-slim AS web
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
# The What's new plugin in vite.config.ts bundles CHANGELOG sections from ../CHANGELOG.md
COPY CHANGELOG.md /app/CHANGELOG.md
RUN npm run build

FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY build.rs build_manual.rs ./
COPY packs packs
# build.rs builds the kwant manual (kwant_help) from these: the features registry, the docs pages, What's new
COPY docs/manual docs/manual
COPY site-src site-src
COPY frontend/src/whatsnew frontend/src/whatsnew
COPY src src
COPY docker docker
COPY --from=web /app/frontend/dist frontend/dist
RUN cargo build --release --locked --bin kwnt

# The CLIs asked for in KWNT_CLIS, with Node only if one of them needs it. Empty when none.
FROM node:24-bookworm-slim AS clis
ARG KWNT_CLIS=""
RUN set -eu; mkdir -p /opt/clis/bin; \
    want() { case ",$(echo "$KWNT_CLIS" | tr -d ' ')," in *",$1,"*) return 0;; *) return 1;; esac; }; \
    for c in $(echo "$KWNT_CLIS" | tr ',' ' '); do \
      case "$c" in claude|codex|grok) ;; *) echo "KWNT_CLIS: unknown CLI '$c' (use claude, codex, grok)" >&2; exit 1;; esac; \
    done; \
    pkgs=""; \
    if want claude; then pkgs="$pkgs @anthropic-ai/claude-code"; fi; \
    if want codex; then pkgs="$pkgs @openai/codex"; fi; \
    if [ -n "$pkgs" ]; then \
      npm install -g --prefix /opt/clis --no-fund --no-audit $pkgs && npm cache clean --force \
      && cp /usr/local/bin/node /opt/clis/bin/node; \
    fi; \
    if want grok; then \
      apt-get update && apt-get install -y --no-install-recommends curl ca-certificates; \
      export HOME=/tmp/grok; mkdir -p "$HOME"; \
      curl -fsSL https://x.ai/cli/install.sh | bash \
      && cp -L "$HOME/.grok/bin/grok" /opt/clis/bin/grok; \
    fi; \
    ls /opt/clis/bin

# ffmpeg and ffprobe, so bots can look inside videos (src/server/video.rs): FFmpeg from the pinned
# release tarball, checked by sha256, LGPL, with only the formats kwant reads (packaging/ffmpeg/build.sh).
# Runs on the build platform and cross-compiles for the target, so the arm64 image never compiles under
# QEMU; a cross build still installs the native gcc, which configure uses as host_cc for its build-time
# tools ("Host compiler lacks C11 support" without it). Debian's own `ffmpeg --no-install-recommends`
# would add 186 packages, 387 MB (Nov 29 2026).
FROM --platform=$BUILDPLATFORM debian:bookworm-slim AS ffmpeg
ARG TARGETARCH
ARG BUILDARCH
RUN set -eu; \
    case "$TARGETARCH" in \
      amd64) triple=x86-64-linux-gnu ;; \
      arm64) triple=aarch64-linux-gnu ;; \
      *) echo "no ffmpeg build for $TARGETARCH (amd64, arm64)" >&2; exit 1 ;; \
    esac; \
    if [ "$TARGETARCH" = "$BUILDARCH" ]; then cc="gcc libc6-dev"; else cc="gcc libc6-dev gcc-$triple libc6-dev-$TARGETARCH-cross"; fi; \
    apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl xz-utils make $cc \
      $(if [ "$TARGETARCH" = amd64 ]; then echo nasm; fi) \
 && rm -rf /var/lib/apt/lists/*
COPY packaging/ffmpeg /src/ffmpeg
RUN /src/ffmpeg/build.sh "linux-$TARGETARCH" /opt/ffmpeg

FROM debian:bookworm-slim AS runtime
ARG KWNT_CLIS=""
# kwnt needs CA certificates, and git (2.31+) with ssh for Dev mode, which reads every watched repo
# with git; the CLIs' own tools want a few more basics.
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates git openssh-client \
      $(if [ -n "$KWNT_CLIS" ]; then echo curl procps ripgrep less; fi) \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 10001 --create-home --home-dir /home/kwnt --shell /bin/bash kwnt \
 && mkdir -p /data && chown kwnt:kwnt /data
COPY --from=clis /opt/clis /opt/clis
COPY --from=ffmpeg /opt/ffmpeg/ffmpeg /opt/ffmpeg/ffprobe /usr/local/bin/
COPY --from=ffmpeg /opt/ffmpeg/LICENSE-ffmpeg.txt /usr/share/doc/kwant/LICENSE-ffmpeg.txt
COPY docker/kwnt-entrypoint.sh /usr/local/bin/kwnt-entrypoint
RUN chmod 755 /usr/local/bin/kwnt-entrypoint
ENV PATH=/opt/clis/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin \
    HOME=/home/kwnt \
    KWNT_IN_DOCKER=1 \
    KWNT_HOST=0.0.0.0 \
    KWNT_PORT=8799 \
    KWNT_DATA_DIR=/data \
    KWNT_LAYA_MANAGED=0 \
    LAYA_URL=http://laya:8000
# Not root: CLI sign-ins (`docker compose exec kwnt claude auth login`) land in /home/kwnt.
USER kwnt
WORKDIR /home/kwnt
VOLUME /data
EXPOSE 8799
ENTRYPOINT ["/usr/local/bin/kwnt-entrypoint"]
CMD ["kwnt", "serve"]

# The release image: the same kwnt the release ships for this architecture
FROM runtime AS prebuilt
ARG TARGETARCH
LABEL org.opencontainers.image.source="https://github.com/alexsergivan/kwant" \
      org.opencontainers.image.description="kwant server (kwnt serve), the web UI embedded" \
      org.opencontainers.image.licenses="AGPL-3.0-only"
COPY dist/docker/${TARGETARCH}/kwnt /usr/local/bin/kwnt

# The default (docker compose build, docker build .): kwnt built from this checkout
FROM runtime
COPY --from=build /app/target/release/kwnt /usr/local/bin/kwnt
