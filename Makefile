CARGO ?= $(or $(wildcard $(HOME)/.cargo/bin/cargo),cargo)
NOTES ?= $(wildcard ../my-research-repo/brainstorming)

.PHONY: run
run:
	"$(CARGO)" run --locked $(if $(strip $(NOTES)),-- "$(NOTES)")
