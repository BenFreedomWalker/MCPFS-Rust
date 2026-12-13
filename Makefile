.PHONY: all test smoke clean
all:
	cargo build --release

test:
	cargo test --all-targets

smoke: all
	python3 tests/protocol_stdio.py target/release/mcpfs

clean:
	cargo clean
