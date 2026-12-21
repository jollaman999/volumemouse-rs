# Builds in a container that has Rust and the mingw toolchain, the sources
# mounted read-only. Output: dist/volumemouse-rs.exe
IMAGE ?= floe-release:b70689a06cb5
OUT := target/docker
DIST := dist

IN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static" \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE)

.PHONY: windows test lock demo-gif clean

windows:
	mkdir -p $(OUT) $(DIST)
	$(IN_DOCKER) cargo build --release --target x86_64-pc-windows-gnu
	cp $(OUT)/x86_64-pc-windows-gnu/release/volumemouse-rs.exe $(DIST)/volumemouse-rs.exe

test:
	mkdir -p $(OUT)
	$(IN_DOCKER) cargo test

# Updates Cargo.lock, the one target that writes to the sources.
lock:
	mkdir -p $(OUT)
	docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp -e CARGO_HOME=/out/cargo \
		-v "$(CURDIR)":/src -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE) cargo update

# Draws the README's GIF on this machine (needs Python with Pillow).
demo-gif:
	python3 scripts/demo_gif.py docs/demo.gif

clean:
	rm -rf target $(DIST)
