#!/usr/bin/env bash
# Install the cargo-nextest that `scripts/check.sh test` (the gate) and
# `scripts/check.sh service` run.
#
# This is the single place its version and release digest are pinned (54.5
# D-09). Every gate path runs it before scripts/check.sh: the container gate
# (scripts/check-in-container.sh, into the cached /ctarget/tools/bin), CI's
# `Test`, `Sequential 2-CPU check` and `Service tests` jobs, and the
# devcontainer workflow's runCmd. A developer runs it once on a fresh machine.
#
# The release tarball is downloaded over HTTPS and its sha256 checked BEFORE
# anything is extracted; a mismatch fails closed. Only the x86_64 Linux asset
# is pinned, so any other machine is refused rather than handed an unchecked
# binary.
#
# usage: scripts/install-nextest.sh [BIN_DIR]
#   BIN_DIR defaults to ${CARGO_HOME:-$HOME/.cargo}/bin
set -euo pipefail

NEXTEST_VERSION=0.9.152
NEXTEST_SHA256=d039b43c3e0958441b6ad0a39c8884d018b3d2e8fb9928f209074b1100b5e17a

BIN_DIR="${1:-${CARGO_HOME:-$HOME/.cargo}/bin}"
ASSET="cargo-nextest-${NEXTEST_VERSION}-x86_64-unknown-linux-gnu.tar.gz"
URL="https://github.com/nextest-rs/nextest/releases/download/cargo-nextest-${NEXTEST_VERSION}/${ASSET}"

# First line of `cargo-nextest nextest --version`, or nothing when the binary
# is absent or does not run. It reads `cargo-nextest 0.9.152 (<commit> <date>)`.
installed_version() {
    if [ -x "$BIN_DIR/cargo-nextest" ]; then
        "$BIN_DIR/cargo-nextest" nextest --version 2>/dev/null | head -n 1 || true
    fi
}

# Whether that first line names the pinned version (and not, say, 0.9.1520).
is_pinned() {
    case "$1" in
        "cargo-nextest $NEXTEST_VERSION" | "cargo-nextest $NEXTEST_VERSION "*) return 0 ;;
        *) return 1 ;;
    esac
}

if is_pinned "$(installed_version)"; then
    echo "==> cargo-nextest $NEXTEST_VERSION already installed in $BIN_DIR"
    exit 0
fi

arch="$(uname -m)"
if [ "$arch" != x86_64 ]; then
    echo "error: scripts/install-nextest.sh pins only the x86_64 Linux asset; this machine is $arch" >&2
    exit 1
fi

missing=()
for tool in curl tar sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done
if [ "${#missing[@]}" -gt 0 ]; then
    echo "error: scripts/install-nextest.sh needs ${missing[*]}, which is not installed" >&2
    exit 1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "$WORK_DIR"' EXIT

echo "==> downloading $URL"
curl --proto '=https' --tlsv1.2 -fsSL -o "$WORK_DIR/$ASSET" "$URL"

if ! (cd "$WORK_DIR" && echo "$NEXTEST_SHA256  $ASSET" | sha256sum -c --status); then
    actual="$(sha256sum "$WORK_DIR/$ASSET" | cut -d' ' -f1)"
    echo "error: cargo-nextest tarball checksum mismatch" >&2
    echo "  expected: $NEXTEST_SHA256" >&2
    echo "  actual:   $actual" >&2
    exit 1
fi
echo "==> checksum OK: $ASSET sha256 $NEXTEST_SHA256"

tar -xzf "$WORK_DIR/$ASSET" -C "$WORK_DIR"
mkdir -p "$BIN_DIR"
install -m 0755 "$WORK_DIR/cargo-nextest" "$BIN_DIR/cargo-nextest"

got="$(installed_version)"
if ! is_pinned "$got"; then
    echo "error: installed $BIN_DIR/cargo-nextest reports '${got:-nothing}', expected 'cargo-nextest $NEXTEST_VERSION'" >&2
    exit 1
fi
echo "==> installed cargo-nextest $NEXTEST_VERSION into $BIN_DIR"
