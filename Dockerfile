FROM rust:1-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY migrations ./migrations
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 app
COPY --from=build /app/target/release/wallet-system-api /app/target/release/reconcile-mpesa /usr/local/bin/
USER app
ENV NODE_ENV=production RUST_LOG=info
EXPOSE 3000
# Migrations run at startup (RUN_MIGRATIONS=true by default).
CMD ["wallet-system-api"]
