CARGO ?= $(or $(wildcard $(HOME)/.cargo/bin/cargo),cargo)
NOTES ?=

.PHONY: run run-library
run:
	"$(CARGO)" run --locked -- --community-local

run-library:
	"$(CARGO)" run --locked $(if $(strip $(NOTES)),-- "$(NOTES)")
