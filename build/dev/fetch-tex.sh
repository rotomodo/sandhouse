#!/usr/bin/env bash
# Downloads what the LaTeX service (crates/latex, docs/guides/latex.md)
# compiles with, if it isn't there already: Tectonic's prebuilt static
# binary, and the TeX bundle it reads every class, package and font from,
# unpacked so compiles never touch the network. Run on every start of the
# dev compose file's `latex` service, and by prod's one-off `sandhouse-tex`
# service on every deploy (the `containers` repo), each into a volume that
# keeps it: once it's there, a run only checks it and exits.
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
# deliberate edit here: the next run downloads the new one next to the old,
# and swaps it in only once it checks out, so a running service keeps
# working meanwhile and a failed download leaves the old one in place.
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

# One run at a time per folder: a second waits, then finds it done.
exec 9>"$DEST/.lock"
flock 9

# Whatever a run leaves half done is removed when it stops, however it
# stops; set once each is made.
tmp=""
part=""
fifo=""
cleanup() { rm -rf ${tmp:+"$tmp"} ${part:+"$part"} ${fifo:+"$fifo"}; }
trap cleanup EXIT

# Tectonic: a single static binary in a tarball.
STAMP="$DEST/.tectonic-$TECTONIC_VERSION"
if [ ! -f "$STAMP" ] || [ ! -x "$DEST/bin/tectonic" ]; then
    log "fetching Tectonic $TECTONIC_VERSION"
    tmp="$(mktemp -d "$DEST/.tectonic.XXXXXX")"
    curl -fL --retry 3 --retry-delay 2 -o "$tmp/tectonic.tar.gz" \
        "https://github.com/tectonic-typesetting/tectonic/releases/download/tectonic%40$TECTONIC_VERSION/$TECTONIC_ASSET"
    echo "$TECTONIC_SHA256  $tmp/tectonic.tar.gz" | sha256sum --check --status \
        || { log "checksum mismatch for $TECTONIC_ASSET" >&2; exit 1; }
    tar -xzf "$tmp/tectonic.tar.gz" -C "$tmp" tectonic
    mkdir -p "$DEST/bin"
    # Renamed into place, so a running service never sees half a binary.
    install -m 0755 "$tmp/tectonic" "$DEST/bin/tectonic.new"
    mv -f "$DEST/bin/tectonic.new" "$DEST/bin/tectonic"
    rm -rf "$tmp"
    tmp=""
    rm -f "$DEST"/.tectonic-*
    touch "$STAMP"
fi

# The bundle's tar stores every file with mode 0000: fine for root, which
# reads regardless, but the service runs as a user (uid 10001 in prod). So
# once unpacked, everything is made readable by all, and folders
# enterable.
readable() { chmod -R u+w,a+rX "$1"; }

# A bundle unpacked before that (so 0000) is put right once, before its
# version is read: unreadable, it would look missing and be downloaded
# again.
if [ -f "$DEST/bundle/SHA256SUM" ] && [ -n "$(find "$DEST/bundle/SHA256SUM" ! -perm -o=r)" ]; then
    log "making the bundle readable to everyone"
    readable "$DEST/bundle"
fi

# The bundle, unpacked into bundle.part and swapped in once it checks out.
if [ -f "$DEST/bundle/SHA256SUM" ] && [ "$(cat "$DEST/bundle/SHA256SUM")" = "$BUNDLE_DIGEST" ]; then
    log "Tectonic and the bundle are already in $DEST"
    exit 0
fi
log "fetching the TeX bundle (2.9 GB) into $DEST/bundle"
part="$DEST/bundle.part"
rm -rf "$part"
mkdir -p "$part"
# The download is hashed as it's unpacked: tee copies it into a named pipe
# that a background sha256sum reads. (Not `tee >(…)` and `wait $!`: in a
# pipeline, bash doesn't set `$!` for that, and `set -u` stops the script.)
fifo="$DEST/.bundle.fifo"
rm -f "$fifo" "$DEST/.bundle.sha256"
mkfifo "$fifo"
sha256sum < "$fifo" | cut -d' ' -f1 > "$DEST/.bundle.sha256" &
hasher=$!
curl -fL --retry 3 --retry-delay 2 --progress-bar "$BUNDLE_URL" \
    | tee "$fifo" \
    | tar -x --no-same-owner -C "$part"
wait "$hasher"
rm -f "$fifo"
fifo=""
got="$(cat "$DEST/.bundle.sha256")"
rm -f "$DEST/.bundle.sha256"
if [ "$got" != "$BUNDLE_SHA256" ]; then
    log "checksum mismatch for the bundle ($got); deleted it, run again to retry" >&2
    exit 1
fi
readable "$part"
if [ "$(cat "$part/SHA256SUM" 2>/dev/null)" != "$BUNDLE_DIGEST" ]; then
    log "the bundle's SHA256SUM isn't the pinned one; deleted it" >&2
    exit 1
fi
# The old bundle, if any, moved aside first: then there's a moment with no
# bundle/, but never a mix of two.
if [ -d "$DEST/bundle" ]; then
    rm -rf "$DEST/bundle.old"
    mv "$DEST/bundle" "$DEST/bundle.old"
fi
mv "$part" "$DEST/bundle"
part=""
rm -rf "$DEST/bundle.old"
log "done"
