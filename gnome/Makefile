# Needs gjs for the tests, glib-compile-schemas and zip for the archive.
# Output: ../dist/volumemouse@jollaman999.github.io.shell-extension.zip
UUID := volumemouse@jollaman999.github.io
DIST ?= ../dist
FILES := metadata.json $(wildcard *.js) icons schemas

.PHONY: all test zip

all: test zip

test:
	gjs -m tests/test.js
	gjs -m tests/audio.js
	gjs -m tests/osd.js
	gjs -m tests/updates.js
	glib-compile-schemas --strict --dry-run schemas

# The compiled schema lets the archive work also when only unpacked.
zip:
	rm -rf ../target/gnome
	mkdir -p $(DIST) ../target/gnome
	cp -r $(FILES) ../LICENSE ../target/gnome
	glib-compile-schemas --strict ../target/gnome/schemas
	rm -f $(DIST)/$(UUID).shell-extension.zip
	cd ../target/gnome && zip -qrX $(abspath $(DIST))/$(UUID).shell-extension.zip $(FILES) \
		LICENSE schemas/gschemas.compiled
