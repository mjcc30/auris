# Auris — image Docker officielle (#109), publiée sur ghcr.io/mjcc30/auris.
#
#   docker build -t ghcr.io/mjcc30/auris:latest .
#   docker run -d --name auris -p 3000:3000 \
#     -v auris-data:/data -v /chemin/musique:/music:ro \
#     --device /dev/snd ghcr.io/mjcc30/auris:latest
#
# The web interface is built in the image (#947): the committed ui/dist is not used.

# ---------- web interface ----------
# Same Node major as nightly.yml / release.yml. The bundle does not depend on the
# target, so this stage runs on the build platform (no emulation when cross-building).
FROM --platform=$BUILDPLATFORM node:22-bookworm-slim AS ui
WORKDIR /build/ui
COPY ui/package.json ui/package-lock.json ./
RUN npm ci
COPY ui/index.html ui/tsconfig.json ui/vite.config.ts ./
COPY ui/public public
COPY ui/src src
RUN npm run build

# ---------- build ----------
# GIT_REV identifie le commit embarque dans une image build localement :
#   docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .
ARG GIT_REV=unknown
FROM rust:1-bookworm AS builder
RUN apt-get update && apt-get install -y --no-install-recommends \
      libasound2-dev libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY --from=ui /build/ui/dist ui/dist
# .git is not in the build context: the build scripts take the commit from
# GIT_REV (#952). Declared here so a new commit keeps the dependency layer.
ARG GIT_REV=unknown
# cache BuildKit : rebuilds locaux rapides (deps cargo conservees entre builds).
# /usr/local/cargo lui-meme contient le toolchain : on ne monte que registry + git.
# /build/target reste dans la layer (sinon un cache-hit du RUN ne restaure pas le
# mount et le COPY --from=builder /build/target/release/auris echoue).
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    cargo build --release -p auris

# ---------- runtime ----------
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      libasound2 libssl3 ca-certificates ffmpeg \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --home /data --shell /usr/sbin/nologin auris
COPY --from=builder /build/target/release/auris /usr/local/bin/auris
ARG GIT_REV=unknown
LABEL org.opencontainers.image.revision="${GIT_REV}" \
      org.opencontainers.image.source="https://github.com/mjcc30/auris"

# AURIS_CONTAINER_IMAGE: no in-place update, stable releases only (#952).
ENV AURIS_DATA_DIR=/data \
    AURIS_HOST=0.0.0.0 \
    AURIS_PORT=3000 \
    AURIS_AUTO_UPDATE=false \
    AURIS_CONTAINER_IMAGE=1
EXPOSE 3000
VOLUME ["/data"]
# /dev/snd est monté au lancement (--device /dev/snd ou devices: [/dev/snd])
# pour la lecture locale sur le DAC de l'hôte ; sans montage, Auris tourne
# en mode « rendu vers un autre Auris / DLNA / navigateur ».
USER root
ENTRYPOINT ["/usr/local/bin/auris"]
CMD ["serve"]
