.PHONY: build test check demo

build:
	cargo build --release --locked

test:
	cargo test --locked

check:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked

demo: build
	swift docs/demo/render.swift
