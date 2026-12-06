# MarkShot developer commands. Run `make help` for the list.

CONTAINER    ?= $(shell command -v podman 2>/dev/null || command -v docker 2>/dev/null)
BUILDER_IMG  := markshot-deb-builder:ubuntu24.04
SCHEMA_DIR   := target/schemas

# Container builds use their own target dir so host and container artifacts
# (built against different glibc/GTK versions) never mix.
CONTAINER_ENV := -e CARGO_TARGET_DIR=/src/target/container \
                 -e CARGO_HOME=/src/target/container-cargo-home

# Rootless podman maps container root to the current user; docker needs --user.
ifneq ($(findstring docker,$(notdir $(CONTAINER))),)
CONTAINER_USER := --user $(shell id -u):$(shell id -g)
endif

.PHONY: help run schemas build test lint fmt deb deb-local builder install-deb clean

help:
	@echo "make run          Build and run MarkShot from the source tree (ARGS=\"--background\" etc.)"
	@echo "make test         cargo test"
	@echo "make lint         cargo fmt --check + clippy (warnings are errors)"
	@echo "make fmt          Format the code"
	@echo "make deb          Build dist/markshot_<ver>-1_<arch>.deb in an Ubuntu 24.04 container"
	@echo "make deb-local    Build the .deb on this machine (installs only on this distro or newer)"
	@echo "make install-deb  sudo apt install the built .deb"
	@echo "make clean        Remove build output"

schemas:
	@mkdir -p $(SCHEMA_DIR)
	glib-compile-schemas --strict --targetdir=$(SCHEMA_DIR) data

run: schemas
	GSETTINGS_SCHEMA_DIR=$(SCHEMA_DIR) MARKSHOT_ICON_DIR="$(CURDIR)/data/icons/hicolor/symbolic/apps" XDG_DATA_DIRS="$(CURDIR)/data:$${XDG_DATA_DIRS:-/usr/local/share:/usr/share}" cargo run -- $(ARGS)

build:
	cargo build --release --locked

test:
	cargo test --locked

lint:
	cargo fmt --check
	cargo clippy --locked --all-targets -- -D warnings

fmt:
	cargo fmt

builder:
	@test -n "$(CONTAINER)" || { echo "error: podman or docker is required for 'make deb' (or use 'make deb-local')"; exit 1; }
	$(CONTAINER) build -t $(BUILDER_IMG) -f packaging/Containerfile packaging

deb: builder
	$(CONTAINER) run --rm $(CONTAINER_USER) $(CONTAINER_ENV) \
		-v "$(CURDIR)":/src:Z -w /src $(BUILDER_IMG) packaging/build-deb.sh

deb-local:
	packaging/build-deb.sh

install-deb:
	sudo apt install ./dist/*.deb

clean:
	cargo clean
	rm -rf dist
