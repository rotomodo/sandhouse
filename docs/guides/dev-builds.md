# Dev builds and the container's memory

Why the dev container (`ant_dev_app`, `dx serve`) runs out of memory, how
to tell, and what keeps it from happening.

## What uses the memory

On every rebuild, inside the app container:

- **wasm-bindgen** needs about 60× the `.wasm`'s size: 5.3 GB for an
  82 MB `.wasm`. It runs while the server binary is still linking.
- **`dx serve`** reads the whole `.wasm` and server binary into memory to
  find the `asset!`s in them, and keeps most of that memory afterwards
  (3.8 GB once seen).
- The app server itself is small (about 0.4 GB, the embedding model
  included).

So the memory needed tracks the size of the dev binaries, and those grow
with every feature. Unoptimized Rust is the bulk of it: in the 82 MB
`.wasm`, 55 MB was code (the UI's components, plus Dioxus and serde code
generated for each) and 21 MB the function names.

## How to tell

dx 0.7 ignores wasm-bindgen's exit status, so a wasm-bindgen killed for
memory shows up as:

```
ERROR Build failed: Failed to write executable
      1: No such file or directory (os error 2)
```

The server half still builds, so `/api/health` answers and the container
can even turn healthy, but the browser gets dx's "Dioxus Build" page (as
raw HTML) instead of the app. To confirm, look for the kill in the Docker
VM's kernel log:

```sh
docker run --rm --privileged alpine dmesg | grep -i "killed process"
```

## What keeps it down

`[profile.wasm-dev]` in `Cargo.toml`:

- `opt-level = 1`: the `.wasm` went from 82 MB to 31 MB and wasm-bindgen
  from 5.3 GB to 2.3 GB (Nov 2026). Recompiling the UI crate takes about
  12 s longer (41 s against 28 s on an M-series Mac), wasm-bindgen about 5 s
  less.
- `debug = false`: debug info roughly doubled the `.wasm` (it was killed
  at 126 MB with line tables). Browser panics lose file and line numbers.

Before raising Docker's memory limit again, measure: the size of
`target/wasm32-unknown-unknown/wasm-dev/sandhouse.wasm` after a host
build, and wasm-bindgen's peak on it (dx keeps its copy in `~/.dx/tools/`):

```sh
/usr/bin/time -l ~/.dx/tools/wasm-bindgen-0.2.*/wasm-bindgen --target web \
  --debug --keep-debug --keep-lld-exports --no-typescript \
  --out-dir /tmp/bg target/wasm32-unknown-unknown/wasm-dev/sandhouse.wasm
```

Also avoid saving files while the container builds: each save starts
another build next to the one still running, and a save of `Cargo.lock`
mid-write fails the build outright.
