#!/usr/bin/env bash
set -euo pipefail

# Build a pull request's test copy of nixmac: the same release build under its
# own name and bundle identifier, so it installs beside the real app instead of
# replacing it. Leaves the unsigned app and DMG in target/pr-app/{macos,dmg}.
#
# Run it after `bun run desktop:build`, with the same NIXMAC_* environment. It
# reuses that build's frontend, sidecars and compiled dependencies.

if [[ ! "${1:-}" =~ ^[1-9][0-9]*$ ]]; then
	echo "usage: $0 <pull-request-number>" >&2
	exit 2
fi

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
BUNDLE_DIR="$REPO_ROOT/target/release/bundle"
PR_APP_DIR="$REPO_ROOT/target/pr-app"

# The app reads its identifier to keep its hands off what it would otherwise
# share with the installed nixmac (src-tauri/src/system/pull_request_build.rs).
# Without the LaunchDaemon plist, macOS cannot register a second helper either,
# and an empty updater key makes the copy refuse every update.
config=$(jq -nc --arg name "nixmac-pr$1" --arg identifier "com.darkmatter.nixmac.pr$1" '{
	productName: $name,
	identifier: $identifier,
	build: { beforeBuildCommand: null },
	bundle: {
		createUpdaterArtifacts: false,
		externalBin: ["binaries/nixmac-helper", "binaries/nixmac-sync-agent"],
		macOS: { files: { "Library/LaunchDaemons/com.darkmatter.nixmac.helper.plist": null } }
	},
	plugins: {
		"deep-link": { desktop: { schemes: [$name] } },
		updater: { endpoints: [], pubkey: "" }
	}
}')

# Tauri always bundles into BUNDLE_DIR, and the release steps expect to find
# exactly one app there. Set the real app aside while this one builds.
rm -rf "$PR_APP_DIR"
mv "$BUNDLE_DIR" "$BUNDLE_DIR.real"
(cd "$REPO_ROOT/apps/native" && bun run tauri build --config "$config")
mv "$BUNDLE_DIR" "$PR_APP_DIR"
mv "$BUNDLE_DIR.real" "$BUNDLE_DIR"
