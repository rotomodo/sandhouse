#!/usr/bin/env bash
# Downloads what the LaTeX service (crates/latex, docs/guides/latex.md)
# compiles with, if it isn't there already: Tectonic's prebuilt static
# binary, and the TeX bundle it reads every class, package and font from,
# unpacked so compiles never touch the network. Run by the dev compose
# file's `latex` service on every start (into a volume), and by the
# production image's build.
#
#   TEX_DIR=/opt/tex build/dev/fetch-tex.sh
#     -> /opt/tex/bin/tectonic, /opt/tex/bundle/{SHA256SUM,article.cls,…}
#
# Pinned, with sha256s: Tectonic 0.17.0, and its default bundle (TeX Live
# 2022, `tlextras-2022.0r0`, the one `default_bundle_v33.tar` points at).
# The bundle is a 2.9 GB tar of 135,000 files stored flat and uncompressed;
# it's unpacked as it downloads (about 2.8 GB on disk) and checked twice:
# the tar's own sha256, and the bundle's digest file (SHA256SUM) that
# Tectonic keys its caches on. Moving to a newer bundle or Tectonic is a
# deliberate edit here.
set -euo pipefail

TECTONIC_VERSION="0.17.0"
BUNDLE_URL="https://data1b.fullyjustified.net/tlextras-2022.0r0.tar"
BUNDLE_SHA256="425685e124746c15ba9bb8e0596bdaad98fce886afa347fbcf9ec0e9acd7fe79"
BUNDLE_DIGEST="6ffe055852f8faf66c0acbe1a7fb27f87b869a90bad1204f3bf4d9683f597c7c"

DEST="${TEX_DIR:?set TEX_DIR to where the TeX files go}"

log() { echo "[fetch-tex] $*"; }

case "$(uname -m)" in
    x86_64)
        TECTONIC_ASSET="tectonic-$TECTONIC_VERSION-x86_64-unknown-linux-musl.tar.gz"
        TECTONIC_SHA256="8533d07f9ccbd7a65824b9e0459041bca34af1eb33daba48f59215593753a3b7"
        ;;
    aarch64 | arm64)
        TECTONIC_ASSET="tectonic-$TECTONIC_VERSION-aarch64-unknown-linux-musl.tar.gz"
        TECTONIC_SHA256="b10954a95404f3ab2328d2fa59a5ebab8e657f893fab096f98be8db7c0c979b8"
        ;;
    *)
        log "no Tectonic build pinned for $(uname -m)" >&2
        exit 1
        ;;
esac

mkdir -p "$DEST"

# Tectonic: a single static binary in a tarball.
STAMP="$DEST/.tectonic-$TECTONIC_VERSION"
if [ ! -f "$STAMP" ] || [ ! -x "$DEST/bin/tectonic" ]; then
    log "fetching Tectonic $TECTONIC_VERSION"
    tmp="$(mktemp -d "$DEST/.tectonic.XXXXXX")"
    trap 'rm -rf "$tmp"' EXIT
    curl -fL --retry 3 --retry-delay 2 -o "$tmp/tectonic.tar.gz" \
        "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40$TECTONIC_VERSION/$TECTONIC_ASSET"
    echo "$TECTONIC_SHA256  $tmp/tectonic.tar.gz" | sha256sum --check --status \
        || { log "checksum mismatch for $TECTONIC_ASSET" >&2; exit 1; }
    tar -xzf "$tmp/tectonic.tar.gz" -C "$tmp" tectonic
    mkdir -p "$DEST/bin"
    install -m 0755 "$tmp/tectonic" "$DEST/bin/tectonic"
    rm -rf "$tmp"
    trap - EXIT
    touch "$STAMP"
fi

# The bundle, written to bundle.part and renamed once it checks out.
if [ -f "$DEST/bundle/SHA256SUM" ] && [ "$(cat "$DEST/bundle/SHA256SUM")" = "$BUNDLE_DIGEST" ]; then
    log "Tectonic and the bundle are already in $DEST"
    exit 0
fi
log "fetching the TeX bundle (2.9 GB) into $DEST/bundle"
part="$DEST/bundle.part"
rm -rf "$part" "$DEST/bundle"
mkdir -p "$part"
curl -fL --retry 3 --retry-delay 2 --progress-bar "$BUNDLE_URL" \
    | tee >(sha256sum | cut -d' ' -f1 > "$DEST/.bundle.sha256") \
    | tar -x --no-same-owner -C "$part"
# The hash is written by the process substitution; wait for it.
wait $!
got="$(cat "$DEST/.bundle.sha256")"
rm -f "$DEST/.bundle.sha256"
if [ "$got" != "$BUNDLE_SHA256" ]; then
    rm -rf "$part"
    log "checksum mismatch for the bundle ($got); deleted it, run again to retry" >&2
    exit 1
fi
if [ "$(cat "$part/SHA256SUM" 2>/dev/null)" != "$BUNDLE_DIGEST" ]; then
    rm -rf "$part"
    log "the bundle's SHA256SUM isn't the pinned one; deleted it" >&2
    exit 1
fi
mv "$part" "$DEST/bundle"
log "done"
