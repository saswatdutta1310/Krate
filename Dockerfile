# syntax=docker/dockerfile:1.7

FROM rust:1.85-bookworm AS builder
WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY migrations migrations

RUN cargo build --release -p api -p mock-psp

FROM debian:bookworm-slim AS runtime
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home stackcrate

WORKDIR /app
COPY --from=builder /app/target/release/api /usr/local/bin/stackcrate-api
COPY --from=builder /app/target/release/mock-psp /usr/local/bin/stackcrate-mock-psp
COPY --from=builder /app/migrations /app/migrations

USER stackcrate
ENV API_ADDR=0.0.0.0:8080
EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/health || exit 1

CMD ["stackcrate-api"]
