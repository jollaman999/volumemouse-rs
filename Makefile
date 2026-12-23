# Builds in a container that has Rust and the mingw toolchain (see Dockerfile),
# the sources mounted read-only. Output: dist/volumemouse-rs.exe
#
# `make mac` runs on a Mac with Rust and Xcode's command line tools instead.
# Output: dist/volumemouse-rs.app, for both processors and not signed, and
# dist/volumemouse-rs-mac.zip
#
# `make linux` builds in a container of its own, made from Dockerfile.linux,
# whose old glibc lets the program run on older systems too. `make test` runs
# there as well: the tests are linked with the sound server's library.
# Output: dist/volumemouse-rs-linux-x86_64.tar.gz, and the program alone,
# which updates download, dist/volumemouse-rs-linux-x86_64
#
# `make sums` lists the SHA-256 of a release's files, all of them in dist, in
# dist/SHA256SUMS. Updates need it, and the files' names as they are.
#
# CARGO_FLAGS="--features dev" makes a build that takes the latest release
# from a file, to try updates. `make sums` refuses it.
IMAGE ?= volumemouse-build
OUT := target/docker
DIST := dist
CARGO_FLAGS ?=

IN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-e CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="-C target-feature=+crt-static" \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(OUT)":/out -w /src $(IMAGE)

LINUX_IMAGE ?= volumemouse-linux:$(shell sha256sum Dockerfile.linux | cut -c1-12)
LINUX_OUT := target/docker-linux
DOCKER_FLAGS ?=

IN_LINUX_DOCKER = docker run --rm $(DOCKER_FLAGS) -u $$(id -u):$$(id -g) -e HOME=/tmp \
	-e CARGO_HOME=/out/cargo -e CARGO_TARGET_DIR=/out \
	-v "$(CURDIR)":/src:ro -v "$(CURDIR)/$(LINUX_OUT)":/out -w /src $(LINUX_IMAGE)

LINUX_NAME := volumemouse-rs-linux-x86_64
LINUX_FILES := $(LINUX_OUT)/release/volumemouse-rs $(LINUX_OUT)/release/volumemouse-rs.png \
	packaging/linux/volumemouse-rs.desktop LICENSE
LINUX_FOLDER := $(LINUX_OUT)/archive/$(LINUX_NAME)

RELEASE_FILES := volumemouse-rs.exe $(LINUX_NAME) $(LINUX_NAME).tar.gz volumemouse-rs-mac.zip \
	volumemouse@jollaman999.github.io.shell-extension.zip

MAC_TARGETS := aarch64-apple-darwin x86_64-apple-darwin
APP := $(DIST)/volumemouse-rs.app/Contents

.PHONY: windows mac linux linux-image test sums lock clean

windows:
	mkdir -p $(OUT) $(DIST)
	$(IN_DOCKER) cargo build --release --target x86_64-pc-windows-gnu $(CARGO_FLAGS)
	cp $(OUT)/x86_64-pc-windows-gnu/release/volumemouse-rs.exe $(DIST)/volumemouse-rs.exe

mac:
	mkdir -p $(APP)/MacOS $(APP)/Resources
	MACOSX_DEPLOYMENT_TARGET=11.0 cargo build --release $(MAC_TARGETS:%=--target %) $(CARGO_FLAGS)
	lipo -create -output $(APP)/MacOS/volumemouse-rs $(MAC_TARGETS:%=target/%/release/volumemouse-rs)
	cp target/aarch64-apple-darwin/release/Info.plist $(APP)/Info.plist
	cp target/aarch64-apple-darwin/release/volumemouse-rs.icns $(APP)/Resources/volumemouse-rs.icns
	cp LICENSE $(APP)/Resources/LICENSE
	plutil -lint $(APP)/Info.plist
	rm -f $(DIST)/volumemouse-rs-mac.zip
	ditto -c -k --keepParent $(DIST)/volumemouse-rs.app $(DIST)/volumemouse-rs-mac.zip

linux-image:
	docker image inspect $(LINUX_IMAGE) >/dev/null 2>&1 || docker build -t $(LINUX_IMAGE) - < Dockerfile.linux

linux: linux-image
	mkdir -p $(LINUX_FOLDER) $(DIST)
	$(IN_LINUX_DOCKER) cargo build --release $(CARGO_FLAGS)
	cp $(LINUX_FILES) $(LINUX_FOLDER)/
	cp -T $(LINUX_OUT)/release/volumemouse-rs $(DIST)/$(LINUX_NAME)
	tar -C $(LINUX_OUT)/archive --owner=0 --group=0 -czf $(DIST)/$(LINUX_NAME).tar.gz $(LINUX_NAME)

test: linux-image
	mkdir -p $(LINUX_OUT)
	$(IN_LINUX_DOCKER) cargo test $(CARGO_FLAGS)

sums: SHELL := /bin/bash
sums:
	rm -f $(DIST)/SHA256SUMS
	cd $(DIST) && ls $(RELEASE_FILES) >/dev/null
	cd $(DIST) && for file in $(RELEASE_FILES); do \
		case $$file in \
			*.zip) read="unzip -p" ;; \
			*.tar.gz) read="tar -xzOf" ;; \
			*) read=cat ;; \
		esac; \
		found=$$(set -o pipefail; $$read $$file | { grep -c VOLUMEMOUSE_LATEST || true; }) || exit 1; \
		if [ "$$found" != 0 ]; then echo "$$file is a build with the feature dev" >&2; exit 1; fi; \
	done
	cd $(DIST) && sha256sum $(RELEASE_FILES) > SHA256SUMS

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
