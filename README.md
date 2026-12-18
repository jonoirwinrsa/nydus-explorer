# Nydus Explorer

A macOS desktop app for looking inside [Nydus](https://nydus.dev) container images.

Point it at an image reference and it downloads only the image's metadata layer (the RAFS *bootstrap*, usually well under a few MB), then shows you how the image is put together: which files take up space, how the data is split into blobs and chunks, what is deduplicated, what is prefetched, and which build step produced each layer. You can also view or save any single file from the image without pulling the whole thing.

![Treemap view](docs/treemap.png)

## Features

- **Treemap** of the whole filesystem, sized by file size, with zooming and four colour modes (file type, blob, dedup, prefetch).
- **Files**: a sortable tree of every entry with size, chunk count, mode and owner, plus path search.
- **Blobs**: each data blob's compressed and uncompressed size, compression ratio, chunk and file counts, the build step (Dockerfile instruction) that created it, and the registry manifest layers.
- **Dedup**: how much space identical chunks save, and which content is shared.
- **Prefetch**: the files listed in the image's prefetch table.
- **Details panel** for any file or directory, including its chunk list (blob, offsets, sizes, digests).
- **View / Save as…** for a single file: only that file's chunks are fetched with HTTP range requests, decompressed and checked against their digests. Symlinks are followed inside the image.
- Works with RAFS v5 and v6 bootstraps, lz4 and zstd compression, and blake3 or sha256 chunk digests.

![Dedup view](docs/dedup.png)

## Install and run

Requires Rust (the toolchain version is pinned in `rust-toolchain.toml`; rustup installs it automatically).

```sh
cargo build --release
./target/release/nydus-explorer ghcr.io/dragonflyoss/image-service/nginx:nydus-latest
```

Usage:

```sh
nydus-explorer                      # empty window; type a reference and press Fetch
nydus-explorer <image-reference>    # fetch and open an image from a registry
nydus-explorer <path/to/image.boot> # open a bootstrap file from disk
nydus-explorer --demo               # synthetic image, no network needed
```

You can also drag a bootstrap file onto the window. Files opened from disk show all metadata, but View / Save need the image's blobs, so they only work for images fetched from a registry.

Public images to try:

- `ghcr.io/dragonflyoss/image-service/nginx:nydus-latest` (RAFS v5, lz4, several layers)
- `ghcr.io/dragonflyoss/image-service/ubuntu:nydus-nightly-v6` (RAFS v6, zstd)
- `ghcr.io/dragonflyoss/image-service/alpine:nydus-latest`

Keyboard: `Backspace` (or right-click) goes up a directory in the treemap, `⌘I` shows or hides the details panel.

## Registries and credentials

The app talks to OCI registries directly over HTTPS (plain HTTP only for `localhost`). Anonymous pulls work out of the box. For private images it reads your Docker configuration (`$DOCKER_CONFIG/config.json` or `~/.docker/config.json`):

- `auths.<host>.auth` entries, and
- `credHelpers` / `credsStore`, by running `docker-credential-<name> get` (for example `ecr-login` or `osxkeychain`).

Credentials are only looked up after a registry asks for them, are sent only to that registry and its token service, and are never logged or shown in the UI.

When an image was converted with `nydusify`, its manifest may name the source image it came from. If the image's own config has no build history, the app reads the history from that source image, but only when it lives on the same registry or on Docker Hub.

## How it works

A Nydus image stores metadata and data separately. The **bootstrap** describes every file and lists the chunks that hold its data; the **blobs** hold those chunks, compressed one by one, and are stored in the registry as layers. Containers start by mounting the bootstrap and fetch chunks lazily as files are read. Nydus Explorer reads the bootstrap with the upstream [`nydus-rafs`](https://crates.io/crates/nydus-rafs) crate, and reads individual chunks from blobs the same way a Nydus runtime would.

## Project layout

| Crate | Purpose |
|---|---|
| `crates/model` | In-memory image model: nodes, chunks, blobs, build history, symlink resolution |
| `crates/loader` | Loads a RAFS bootstrap into the model (bounded against malformed input) |
| `crates/registry` | OCI registry client: references, auth, manifests, bootstrap download, blob range reads |
| `crates/content` | Reassembles, decompresses and verifies a file's chunks |
| `crates/analysis` | Directory sizes, per-blob usage, deduplication, prefetch totals |
| `crates/treemap` | Squarified treemap layout |
| `crates/app` | The egui desktop app |

## Development

```sh
cargo test --workspace                       # unit and offline integration tests
cargo test --workspace -- --ignored          # network tests against public ghcr.io / Docker Hub images
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cargo run -p nydus-explorer --example make_icon   # regenerate the app icon in crates/app/assets
```

Test fixtures in `fixtures/` are bootstraps, manifests and configs taken from the public images listed above.

## License

[MIT](LICENSE)
