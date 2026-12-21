FROM rust:1.100.1-bookworm AS builder
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --locked --release --features relay-server --bin octagon-sync-relay-gateway
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
COPY --from=builder /src/target/release/octagon-sync-relay-gateway /usr/local/bin/octagon-sync-relay-gateway
USER 65534:65534
ENTRYPOINT ["/usr/local/bin/octagon-sync-relay-gateway"]
