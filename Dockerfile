FROM rust:1.97.0-slim-trixie@sha256:686a437ead83701e8f871e66e838c3ec55f46b5fc235b025756396ac823bdc51 AS base
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl cmake make g++ && rm -rf /var/lib/apt/lists/*

FROM base AS ui
RUN rustup target add wasm32-unknown-unknown
RUN curl -fsSL https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz -o /tmp/bindgen.tar.gz \
 && echo '9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f  /tmp/bindgen.tar.gz' | sha256sum -c - \
 && tar -xzf /tmp/bindgen.tar.gz -C /usr/local/bin --strip-components=1 wasm-bindgen-0.2.130-x86_64-unknown-linux-musl/wasm-bindgen
COPY api/src/ api/src/
COPY web/ web/
RUN sh web/build.sh

FROM base AS app
COPY api/ api/
COPY plugins/ plugins/
RUN cargo build --manifest-path api/Cargo.toml --locked --release

FROM gcr.io/distroless/cc-debian13:nonroot@sha256:cc66d222f0a7ec996b78a99fe76a969bc80b539a5016ad866c14d1949bc6d0ab
WORKDIR /app
COPY --from=app /app/api/target/release/transparency /app/transparency
COPY --from=ui /app/web/dist/ /app/web/dist/
ENV LOG_DIR=/data/unsigned PORT=8080 OTS_CALENDAR=https://a.pool.opentimestamps.org
USER 65532:65532
EXPOSE 8080
ENTRYPOINT ["/app/transparency"]
