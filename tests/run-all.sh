#!/usr/bin/env sh
set -eu
cargo test --all-targets
cargo build
python3 tests/protocol_stdio.py target/debug/mcpfs
