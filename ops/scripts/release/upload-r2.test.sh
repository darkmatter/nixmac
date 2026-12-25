#!/usr/bin/env bash
set -euo pipefail

# Runs upload-r2.sh with the real AWS CLI against a local HTTP server standing
# in for R2. Uploads happen only on pushes to main and on release tags, so this
# is what catches a missing or incompatible `aws` before a change merges.

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
TMP_DIR="$(mktemp -d)"
SERVER_PID=""
cleanup() {
	if [ -n "$SERVER_PID" ]; then
		kill "$SERVER_PID" 2>/dev/null || true
	fi
	rm -rf "$TMP_DIR"
}
trap cleanup EXIT

BUNDLE="$TMP_DIR/target/release/bundle"
STORE="$TMP_DIR/store"
mkdir -p "$BUNDLE/macos" "$BUNDLE/dmg" "$STORE"
printf 'app archive' >"$BUNDLE/macos/nixmac.app.tar.gz"
printf 'signature' >"$BUNDLE/macos/nixmac.app.tar.gz.sig"
printf 'disk image' >"$BUNDLE/dmg/nixmac_1.2.3_aarch64.dmg"

cat >"$TMP_DIR/server.py" <<'PY'
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
import sys

store, port_file = map(Path, sys.argv[1:])


class Store(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_PUT(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        target = store / self.path.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(body)
        self.send_response(200)
        self.send_header("ETag", '"' + hashlib.md5(body).hexdigest() + '"')
        self.send_header("Content-Length", "0")
        self.end_headers()

    def log_message(self, *args):
        pass


server = HTTPServer(("127.0.0.1", 0), Store)
pending = port_file.with_suffix(".tmp")
pending.write_text(str(server.server_port))
pending.rename(port_file)
server.serve_forever()
PY
python3 "$TMP_DIR/server.py" "$STORE" "$TMP_DIR/port" &
SERVER_PID=$!
for _ in $(seq 50); do
	[ -f "$TMP_DIR/port" ] && break
	sleep 0.1
done
ENDPOINT="http://127.0.0.1:$(cat "$TMP_DIR/port")"

upload() {
	(
		cd "$TMP_DIR"
		# Ignore any AWS profile and proxy configured on the host.
		env AWS_CONFIG_FILE=/dev/null AWS_SHARED_CREDENTIALS_FILE=/dev/null NO_PROXY=127.0.0.1 \
			R2_ACCESS_KEY_ID=test R2_SECRET_ACCESS_KEY=test R2_ENDPOINT="$ENDPOINT" \
			RELEASE_VERSION=1.2.3 RELEASE_TAG="" UPDATE_CHANNEL="$1" \
			bash "$SCRIPT_DIR/upload-r2.sh"
	)
}

assert_published() {
	local prefix="$1" manifest="$2" url="$3"
	local bucket="$STORE/nixmac-releases"
	cmp "$BUNDLE/macos/nixmac.app.tar.gz" "$bucket/$prefix/nixmac.app.tar.gz"
	cmp "$BUNDLE/macos/nixmac.app.tar.gz.sig" "$bucket/$prefix/nixmac.app.tar.gz.sig"
	cmp "$BUNDLE/dmg/nixmac_1.2.3_aarch64.dmg" "$bucket/$prefix/nixmac.dmg"
	jq -e --arg url "$url" '
		.version == "1.2.3"
		and .platforms["darwin-aarch64"].signature == "signature"
		and .platforms["darwin-aarch64"].url == $url + "/nixmac.app.tar.gz"
		and .platforms["darwin-aarch64"].dmg_url == $url + "/nixmac.dmg"
	' "$bucket/$manifest" >/dev/null
}

upload develop
assert_published channels/develop/1.2.3 channels/develop/latest.json \
	https://releases.nixmac.com/channels/develop/1.2.3
if [ -e "$STORE/nixmac-releases/latest.json" ]; then
	echo "FAIL: a develop upload replaced the stable manifest" >&2
	exit 1
fi

upload stable
assert_published 1.2.3 latest.json https://releases.nixmac.com/1.2.3

echo "upload-r2 tests passed"
