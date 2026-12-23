# Builds in a container that has Rust and the mingw toolchain (see Dockerfile),
# the sources mounted read-only. Output: dist/volumemouse-rs.exe
IMAGE ?= volumemouse-build
OUT := target/docker
DIST := dist

IN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static" \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE)

.PHONY: windows test lock clean

windows:
	mkdir -p $(OUT) $(DIST)
	$(IN_DOCKER) cargo build --release --target x86_64-pc-windows-gnu
	cp $(OUT)/x86_64-pc-windows-gnu/release/volumemouse-rs.exe $(DIST)/volumemouse-rs.exe

test:
	mkdir -p $(OUT)
	$(IN_DOCKER) cargo test

.PHONY: image
image:
	docker build -t $(IMAGE) - < Dockerfile

# Updates Cargo.lock, the one target that writes to the sources.
lock:
	mkdir -p $(OUT)
	docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp -e CARGO_HOME=/out/cargo \
		-v "$(CURDIR)":/src -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE) cargo update

clean:
	rm -rf target $(DIST)
