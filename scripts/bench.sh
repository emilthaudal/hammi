#!/bin/sh
# Times the simulation, the most frequent requests and the drawing. The requests need a Postgres, as the tests do.
set -e
cd "$(dirname "$0")/.."
(cd server && cargo test --release --locked bench_ -- --ignored --nocapture --test-threads=1)
(cd web && bun bench/render.ts)
