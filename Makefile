.PHONY: test test-mac test-linux smoke-linux build-mac build-linux lint

MACOS := macos
DAEMON := linux/fivebarsd

test: test-mac test-linux

test-mac:
	cd $(MACOS) && if [ ! -d .build/artifacts/sparkle ]; then swift package --disable-keychain resolve; fi && swift test

test-linux:
	node --test linux/tests/settings_model.test.mjs
	cd $(DAEMON) && cargo test
	cd $(DAEMON) && cargo clippy --all-targets -- -D warnings

smoke-linux: build-linux
	cd $(DAEMON) && uv run tests/smoke.py target/release/fivebarsd

build-mac:
	scripts/build-app.sh

build-linux:
	cd $(DAEMON) && cargo build --release

lint:
	bash -n scripts/*.sh
	bash -n linux/aur/PKGBUILD
	jq empty manifest.json spec/protocol.schema.json spec/vectors.json
	jq -e --arg v "$$(tr -d '[:space:]' < VERSION)" '.schemaVersion == 1 and .version == $$v' manifest.json >/dev/null
	@jq -r '.entryPoints[]' manifest.json | while IFS= read -r ep; do test -f "$$ep" || { echo "missing entryPoint: $$ep" >&2; exit 1; }; done
	@test -z "$$(git ls-files -s | awk '$$1 == "120000" { print }')" || { echo "tracked symlinks break omarchy plugin validate" >&2; exit 1; }
	if command -v node >/dev/null; then for js in site/assets/site.js site/assets/email.js linux/omarchy-plugin/SettingsModel.js; do node --check "$$js" || exit 1; done; fi
