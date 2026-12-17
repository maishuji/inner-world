CARGO ?= $(or $(wildcard $(HOME)/.cargo/bin/cargo),cargo)
NOTES ?=

.PHONY: run run-library deb
run:
	"$(CARGO)" run --locked -- --community-local

run-library:
	"$(CARGO)" run --locked $(if $(strip $(NOTES)),-- "$(NOTES)")

deb:
	"$(CARGO)" build --locked --release --features gtk48 --bin carnet-echo --target-dir target
	python3 packaging/build_deb.py
