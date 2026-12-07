#!/usr/bin/env bash
# Build a Raspberry Pi 64-bit (ARM64) Debian package.
# Compiles natively in a linux/arm64 container (QEMU on an x86_64 host).
# Run from the repo root or debpkg/ directory.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(dirname "$SCRIPT_DIR")"

# The version of the package and of the server in it: the UTC date and the commit.
GIT_HASH="$(git -C "$REPO_ROOT" rev-parse --short HEAD)"
GIT_BRANCH="$(git -C "$REPO_ROOT" rev-parse --abbrev-ref HEAD)"
BUILD_VERSION="$(date -u +%Y-%m-%d)-$GIT_HASH"

echo "==> Building ARM64 .deb $BUILD_VERSION"
echo "    Output: $SCRIPT_DIR/njord_*_arm64.deb"

podman build \
    --platform linux/arm64 \
    --ignorefile "$SCRIPT_DIR/containerignore" \
    --build-arg "BUILD_VERSION=$BUILD_VERSION" \
    --build-arg "GIT_HASH=$GIT_HASH" \
    --build-arg "GIT_BRANCH=$GIT_BRANCH" \
    --target artifact \
    -t njord-arm64-artifact-tmp \
    -f "$SCRIPT_DIR/Containerfile.arm64" \
    "$REPO_ROOT"
CID=$(podman create --platform linux/arm64 njord-arm64-artifact-tmp true)
podman cp "${CID}:/" "$SCRIPT_DIR/"
podman rm "$CID"
podman rmi njord-arm64-artifact-tmp

echo ""
echo "Done:"
ls "$SCRIPT_DIR"/njord_*_arm64.deb 2>/dev/null || echo "  (no .deb found — check build output above)"
