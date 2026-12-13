$ErrorActionPreference = "Stop"
cargo test --all-targets
cargo build
python tests/protocol_stdio.py target/debug/mcpfs.exe
