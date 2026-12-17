# Stage 1: Build Preact + Bulma + ECharts + Leaflet Canvas frontend
FROM node:22-alpine AS web-builder
WORKDIR /app/web
COPY web/package.json web/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/ ./
RUN npm run build

# Stage 2a: cargo-chef base & dependency recipe planner
FROM lukemathwalker/cargo-chef:latest-rust-1-alpine AS chef
RUN apk add --no-cache musl-dev
WORKDIR /app

FROM chef AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
RUN cargo chef prepare --recipe-path recipe.json

# Stage 2b: Cook cached dependencies, then build static musl release binary
FROM chef AS rust-builder
COPY --from=planner /app/recipe.json recipe.json
RUN cargo chef cook --release --recipe-path recipe.json
COPY Cargo.toml Cargo.lock ./
COPY migrations_ecto/ ./migrations_ecto/
COPY dashboards_builtin/ ./dashboards_builtin/
COPY tests/fixtures/ ./tests/fixtures/
COPY crates/ ./crates/
COPY --from=web-builder /app/web/dist ./web/dist
RUN cargo build --locked --release --bin teslamate-rs

# Stage 3: Ultra-lean minimal runtime (< 20 MB with pg_dump)
FROM alpine:3.21
RUN apk add --no-cache ca-certificates tzdata postgresql17-client
COPY --from=rust-builder /app/target/release/teslamate-rs /usr/local/bin/teslamate-rs
EXPOSE 4000
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
  CMD wget -qO- "http://127.0.0.1:${PORT:-4000}/health/ready" >/dev/null 2>&1 || exit 1
ENTRYPOINT ["/usr/local/bin/teslamate-rs"]
