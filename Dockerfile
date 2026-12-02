# Auris — image Docker officielle (#109), publiée sur ghcr.io/mjcc30/auris.
#
#   docker build -t ghcr.io/mjcc30/auris:latest .
#   docker run -d --name auris -p 3000:3000 \
#     -v auris-data:/data -v /chemin/musique:/music:ro \
#     --device /dev/snd ghcr.io/mjcc30/auris:latest
#
# L'UI (ui/dist) est commitée dans le dépôt : pas besoin de Node dans le build.

# ---------- build ----------
# GIT_REV identifie le commit embarque dans une image build localement :
#   docker build --build-arg GIT_REV=$(git rev-parse HEAD) -t auris:local .
ARG GIT_REV=unknown
FROM rust:1-bookworm AS builder
ARG GIT_REV=unknown
RUN apt-get update && apt-get install -y --no-install-recommends \
      libasound2-dev libssl-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY ui/dist ui/dist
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

ENV AURIS_DATA_DIR=/data \
    AURIS_HOST=0.0.0.0 \
    AURIS_PORT=3000 \
    AURIS_AUTO_UPDATE=false
EXPOSE 3000
VOLUME ["/data"]
# /dev/snd est monté au lancement (--device /dev/snd ou devices: [/dev/snd])
# pour la lecture locale sur le DAC de l'hôte ; sans montage, Auris tourne
# en mode « rendu vers un autre Auris / DLNA / navigateur ».
USER root
ENTRYPOINT ["/usr/local/bin/auris"]
CMD ["serve"]
