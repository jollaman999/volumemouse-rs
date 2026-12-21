# Builds in a container that has Rust and the mingw toolchain, the sources
# mounted read-only. Output: dist/volumemouse.exe
IMAGE ?= floe-release:b70689a06cb5
OUT := target/docker
DIST := dist

IN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static" \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE)

.PHONY: windows test clippy lock clean

windows:
	mkdir -p $(OUT) $(DIST)
	$(IN_DOCKER) cargo build --release --target x86_64-pc-windows-gnu
	cp $(OUT)/x86_64-pc-windows-gnu/release/volumemouse.exe $(DIST)/volumemouse.exe

test:
	mkdir -p $(OUT)
	$(IN_DOCKER) cargo test

clippy:
	mkdir -p $(OUT)
	$(IN_DOCKER) cargo clippy --target x86_64-pc-windows-gnu -- -D warnings
	$(IN_DOCKER) cargo clippy --all-targets -- -D warnings

# Updates Cargo.lock, the one target that writes to the sources.
lock:
	mkdir -p $(OUT)
	docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp -e CARGO_HOME=/out/cargo \
		-v "$(CURDIR)":/src -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE) cargo update

clean:
	rm -rf target $(DIST)
