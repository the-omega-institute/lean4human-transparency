FROM rust:1.97.0-slim-trixie@sha256:686a437ead83701e8f871e66e838c3ec55f46b5fc235b025756396ac823bdc51 AS base
WORKDIR /app
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates cmake make g++ && rm -rf /var/lib/apt/lists/*

FROM node:24.22.3-alpine@sha256:116b800c3754b440ee0aa3ed2f20f5bf3d99a554bfd9adeea09ea8017f6e85f5 AS ui
WORKDIR /app/web
COPY web/package*.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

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
