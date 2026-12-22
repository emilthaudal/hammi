FROM oven/bun:1.5-alpine AS web
WORKDIR /web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ .
RUN bun run build

# The build and run images must be the same Debian release.
FROM rust:1.100-trixie AS server
WORKDIR /server
# Dependencies in a layer of their own, so a source change doesn't compile them all again.
COPY server/Cargo.toml server/Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked
COPY server/ .
# The copied files can be older than the placeholder build; touch so cargo sees them as new.
RUN touch build.rs src/main.rs && cargo build --release --locked

FROM debian:13.8-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libssl3t64 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=server /server/target/release/hammi-server /usr/local/bin/hammi-server
COPY --from=web /web/dist /app/web
ENV STATIC_DIR=/app/web \
    DATABASE_PATH=/data/hammi-v2.db \
    PORT=8080
EXPOSE 8080
CMD ["hammi-server"]
