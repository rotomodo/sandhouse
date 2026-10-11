#!/usr/bin/env bash
# Downloads the embedding model (EmbeddingGemma-300m, ONNX export) if it isn't
# there already. Run by the app entrypoint on every start, and fine to run on
# the host too:
#
#   build/dev/fetch-model.sh            # -> ./models/embeddinggemma-300m
#   EMBED_MODEL_DIR=/somewhere build/dev/fetch-model.sh
#
# Pinned to one commit of the Hugging Face repo, with every file checked
# against its sha256, so the model can't change under us: vectors made today
# stay comparable with ones made next year. Moving to a new revision is a
# deliberate edit here, and means re-embedding everything.
#
# Env:
#   EMBED_MODEL_DIR      where the files go
#   EMBED_MODEL_VARIANT  quantized (int8, ~310 MB, default) | q4 (~200 MB)
#                        | fp32 (~1.2 GB). fp16 variants are left out: the
#                        model card says EmbeddingGemma doesn't work in fp16.
#   HF_TOKEN             optional; the repo isn't gated, but authenticated
#                        downloads get kinder rate limits
set -euo pipefail

REPO="onnx-community/embeddinggemma-300m-ONNX"
REVISION="5090578d9565bb06545b4552f76e6bc2c93e4a66"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
DEST="${EMBED_MODEL_DIR:-$REPO_ROOT/models/embeddinggemma-300m}"
VARIANT="${EMBED_MODEL_VARIANT:-quantized}"

log() { echo "[fetch-model] $*"; }

# path -> sha256, at $REVISION.
declare -A FILES=(
    [config.json]=6e1f06404b7163e0325ed2ea3e6781cde50f4a50b31780a95ad0d30e8404d77b
    [tokenizer.json]=4dda02faaf32bc91031dc8c88457ac272b00c1016cc679757d1c441b248b9c47
    [tokenizer_config.json]=3ca953eea6c3c9fcda9cf3df22949ff18b216f7c74bd6459230f3f1013953f3a
    [special_tokens_map.json]=2f7b0adf4fb469770bb1490e3e35df87b1dc578246c5e7e6fc76ecf33213a397
    [added_tokens.json]=50b2f405ba56a26d4913fd772089992252d7f942123cc0a034d96424221ba946
)
case "$VARIANT" in
    quantized)
        FILES[onnx/model_quantized.onnx]=172efde319fe1542dc41f31be6154910b05b78f7a861c265c4600eec906bd6d8
        FILES[onnx/model_quantized.onnx_data]=705626e28e4c23c82ade34566b4197d97f534c12275fa406dfb71e9937d388c0
        ;;
    q4)
        FILES[onnx/model_q4.onnx]=ad1dfee81a70f7944b9b9d1cc6e48075b832881cf33fab2f2b248be78f3f0043
        FILES[onnx/model_q4.onnx_data]=599962c3143b040de2dd05e5975be3e9091dd067cacc6a8f7186e3203bab9e02
        ;;
    fp32)
        FILES[onnx/model.onnx]=ea91fd315a7c152d427d231746f0f811a1ac93beaba656abfdf2b24e091265e4
        FILES[onnx/model.onnx_data]=ef835ae565d8695236652475903078e8ed794c7c35faf1164d78ec3238e8a88d
        ;;
    *)
        log "unknown EMBED_MODEL_VARIANT '$VARIANT' (quantized, q4 or fp32)" >&2
        exit 1
        ;;
esac

# Written last, once every file checks out; a match means nothing to do, so
# restarts don't re-hash hundreds of MB.
STAMP="$DEST/.complete-$VARIANT"
if [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$REVISION" ]; then
    log "$VARIANT model already in $DEST"
    exit 0
fi

matches() { [ -f "$1" ] && echo "$2  $1" | sha256sum --check --status; }

auth=()
if [ -n "${HF_TOKEN:-}" ]; then
    auth=(-H "Authorization: Bearer $HF_TOKEN")
fi

log "fetching $REPO@${REVISION:0:12} ($VARIANT) into $DEST"
for path in "${!FILES[@]}"; do
    sha="${FILES[$path]}"
    target="$DEST/$path"
    if matches "$target" "$sha"; then
        continue
    fi

    mkdir -p "$(dirname "$target")"
    # A run that died between download and rename leaves a finished .part,
    # which curl's resume would answer with an error.
    if matches "$target.part" "$sha"; then
        mv "$target.part" "$target"
        continue
    fi
    log "  $path"
    # Into .part, resuming an interrupted download; only a verified file
    # takes the real name.
    curl -fL --retry 3 --retry-delay 2 -C - --progress-bar "${auth[@]}" \
        -o "$target.part" \
        "https://huggingface.co/$REPO/resolve/$REVISION/$path"
    if ! matches "$target.part" "$sha"; then
        rm -f "$target.part"
        log "checksum mismatch for $path; deleted it, run again to retry" >&2
        exit 1
    fi
    mv "$target.part" "$target"
done

echo "$REVISION" > "$STAMP"
log "done"
