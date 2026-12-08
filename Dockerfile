FROM node:22-bookworm-slim AS media-assets
WORKDIR /assets
COPY third_party/libmedia ./third_party/libmedia
COPY ops/fetch-libmedia.mjs ./ops/fetch-libmedia.mjs
RUN node ops/fetch-libmedia.mjs /assets/vendor/libmedia
FROM rust:1.100-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY web ./web
ARG BUILD_JOBS=1
RUN --mount=type=cache,target=/build/target --mount=type=cache,target=/usr/local/cargo/registry CARGO_BUILD_JOBS=$BUILD_JOBS cargo build --release --locked && cp target/release/nuvio-web /build/nuvio-web
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* && useradd -u 10001 -m nuvio && mkdir /data && chown nuvio:nuvio /data
COPY --from=build /build/nuvio-web /usr/local/bin/nuvio-web
ARG SOURCE_REVISION=local
LABEL org.opencontainers.image.title="Nuvio Web" org.opencontainers.image.revision=$SOURCE_REVISION
COPY --from=media-assets /assets/vendor/libmedia /usr/share/nuvio/libmedia
USER nuvio
ENV DATA_DIR=/data LISTEN_ADDR=0.0.0.0:3000 VENDOR_DIR=/usr/share/nuvio/libmedia
EXPOSE 3000
VOLUME ["/data"]
ENTRYPOINT ["nuvio-web"]
