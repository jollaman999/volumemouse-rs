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
# `make sign-windows` signs dist/volumemouse-rs.exe, in a container made from
# Dockerfile.sign, with a self-signed certificate that is kept with its key
# outside the sources. Windows shows the signature but does not trust it.
# Without the key the program stays as it is, with a warning.
#
# `make sums` signs the Windows program and lists the SHA-256 of a release's
# files, all of them in dist, in dist/SHA256SUMS. Updates need it, and the
# files' names as they are.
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

SIGN_IMAGE ?= volumemouse-sign:$(shell sha256sum Dockerfile.sign | cut -c1-12)
SIGN_CERT ?= $(HOME)/volumemouse-rs/volumemouse-codesign.crt
SIGN_KEY ?= $(HOME)/volumemouse-rs/volumemouse-codesign.key
TIMESTAMP_URL ?= http://timestamp.digicert.com

IN_SIGN_DOCKER = docker run --rm -u $$(id -u):$$(id -g) \
	-v "$(SIGN_CERT)":/sign/cert.pem:ro -v "$(SIGN_KEY)":/sign/key.pem:ro \
	-v "$(CURDIR)/$(DIST)":/dist -w /dist $(SIGN_IMAGE)

.PHONY: windows sign-windows mac linux linux-image test sums lock clean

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

# The timestamp keeps the signature valid after the certificate expires.
sign-windows:
	@if [ ! -f "$(SIGN_KEY)" ] || [ ! -f "$(SIGN_CERT)" ]; then \
		echo "warning: no $(SIGN_KEY) or $(SIGN_CERT): the Windows program is not signed" >&2; \
		exit 0; \
	fi; \
	set -e; \
	docker image inspect $(SIGN_IMAGE) >/dev/null 2>&1 || docker build -t $(SIGN_IMAGE) - < Dockerfile.sign; \
	$(IN_SIGN_DOCKER) osslsigncode sign -certs /sign/cert.pem -key /sign/key.pem -h sha256 \
		-n volumemouse-rs -i https://github.com/jollaman999/volumemouse-rs \
		-ts $(TIMESTAMP_URL) -in volumemouse-rs.exe -out signed.exe; \
	$(IN_SIGN_DOCKER) osslsigncode verify -CAfile /sign/cert.pem \
		-TSA-CAfile /etc/ssl/certs/ca-certificates.crt -in signed.exe; \
	mv $(DIST)/signed.exe $(DIST)/volumemouse-rs.exe

sums: SHELL := /bin/bash
sums: sign-windows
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
