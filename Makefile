# Builds in a container that has Rust and the mingw toolchain (see Dockerfile),
# the sources mounted read-only. Output: dist/volumemouse-rs.exe
#
# `make mac` runs on a Mac with Rust and Xcode's command line tools instead.
# Output: dist/volumemouse-rs.app, for both processors and not signed, and
# dist/volumemouse-rs-mac.zip
IMAGE ?= volumemouse-build
OUT := target/docker
DIST := dist

IN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static" \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE)

MAC_TARGETS := aarch64-apple-darwin x86_64-apple-darwin
APP := $(DIST)/volumemouse-rs.app/Contents

.PHONY: windows mac test lock clean

windows:
	mkdir -p $(OUT) $(DIST)
	$(IN_DOCKER) cargo build --release --target x86_64-pc-windows-gnu
	cp $(OUT)/x86_64-pc-windows-gnu/release/volumemouse-rs.exe $(DIST)/volumemouse-rs.exe

mac:
	mkdir -p $(APP)/MacOS $(APP)/Resources
	MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release $(MAC_TARGETS:%=--target %)
	lipo -create -output $(APP)/MacOS/volumemouse-rs $(MAC_TARGETS:%=target/%/release/volumemouse-rs)
	cp target/aarch64-apple-darwin/release/Info.plist $(APP)/Info.plist
	cp target/aarch64-apple-darwin/release/volumemouse-rs.icns $(APP)/Resources/volumemouse-rs.icns
	cp LICENSE $(APP)/Resources/LICENSE
	plutil -lint $(APP)/Info.plist
	rm -f $(DIST)/volumemouse-rs-mac.zip
	ditto -c -k --keepParent $(DIST)/volumemouse-rs.app $(DIST)/volumemouse-rs-mac.zip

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
