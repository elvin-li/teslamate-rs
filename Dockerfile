# Stage 1: Build Preact + Bulma + ECharts + Leaflet Canvas frontend
FROM node:22-alpine AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Stage 2: Static musl release binary with compile-time Brotli-11 embedded assets
FROM rust:1-alpine AS rust-builder
RUN apk add --no-cache musl-dev
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY migrations_ecto/ ./migrations_ecto/
COPY dashboards_builtin/ ./dashboards_builtin/
COPY tests/fixtures/ ./tests/fixtures/
COPY crates/ ./crates/
COPY --from=web-builder /app/web/dist ./web/dist
RUN cargo build --release --bin teslamate-rs

# Stage 3: Ultra-lean minimal runtime (< 20 MB with pg_dump)
FROM alpine:3.21
RUN apk add --no-cache ca-certificates tzdata postgresql17-client
COPY --from=rust-builder /app/target/release/teslamate-rs /usr/local/bin/teslamate-rs
EXPOSE 4000
ENTRYPOINT ["/usr/local/bin/teslamate-rs"]
