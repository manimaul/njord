# Njord

![Logo](./crates/njord-web/assets/njord.jpg "Logo")

Njord is a Marine Electronic Navigational Chart (ENC) server that ingests S-57 hydrographic chart files and serves them
as MVT (Mapbox Vector Tiles). It does **not** strictly follow IHO S-52 display specifications. Live demo: https://njord.mxmariner.com

![Screenshot](./screenshot.png "Screenshot")

## Documentation

- [Design documentation](docs/DESIGN.md) (written for the Kotlin implementation)
- [NOAA ENC update cron](docs/NOAA_ENC_UPDATE_CRON.md)
- [Staging environment plan](docs/STAGING_ENVIRONMENT_PLAN.md): how the staging environment was built, and why it is shaped as it is
- [Decluttering the depth labels](docs/SOUNDING_DECLUTTER.md): which soundings a crowded chart shows, and the font file a client that bundles the style needs
- [Chart access control](docs/CHART_ACCESS_CONTROL.md): restricted (license-encumbered) charts and who is served them. All three of its stages are built and run in staging (since 2026-11-29); production does not have them yet
- [Sourcing Brazilian S-57 charts](docs/BRAZIL_ENC_SOURCING.md): an investigation (2026-11-29). Brazil's ENCs are not downloadable or unrestricted; the licensed route is IC-ENC's ECD Service
- [Sourcing Argentine S-57 charts](docs/ARGENTINA_ENC_SOURCING.md): the same investigation for Argentina (2026-11-29), with the same answer
- [Sourcing New Zealand S-57 charts](docs/NEW_ZEALAND_ENC_SOURCING.md): the same investigation for LINZ (2026-11-29). The free ENCs are S-63 encrypted and licensed for a mariner's own system only; an open but stale derived dataset exists
- [Automatic routes](docs/AUTO_ROUTE.md): the route search behind `POST /v1/route`, its rules, its grid and its measurements
- [S-52 adherence audit](docs/S52_ADHERENCE_AUDIT.md): where the chart differs from the IHO presentation library, by importance (2026-12-30), and which differences are deliberate
- [Symbol placement audit](docs/SYMBOL_PLACEMENT_AUDIT.md): which symbols and labels the server places itself, and why (2026-12-31)
- [Decluttering the names of waters and land](docs/AREA_LABEL_DECLUTTER.md): how often the name of a sea or an island is on the chart, and where
- [Rust doc comment standards](docs/rustdoc_standards.md): every `///` and `//!` comment follows it
- [Release notes](RELEASE_NOTES.md)

Njord is a Cargo workspace (`crates/`): an axum server and a Leptos (WebAssembly) web UI that only meet at the HTTP
API. It was ported from Kotlin/Native and Kotlin/JS in October 2026; the Kotlin code, and the port plan it was removed
under, remain in the git history (`master`).

| Crate | Purpose |
|---|---|
| `njord-model` | Shared API types; builds for native and `wasm32` (the contract with the web UI) |
| `njord-geo` | Tile system, Web Mercator math, clipping, MVT encoding |
| `njord-s57` | S-57 and shapefile reading through GDAL (the only crate that links GDAL) |
| `njord-symbology` | Style JSON generation and per-feature symbology |
| `njord-db` | PostGIS queries and schema migrations |
| `njord-server` | The axum HTTP server (`njord-server`: tiles, API, ingest and region export workers) and `njord-ingest` (the workers alone) |
| `njord-router` | The automatic route search: the routing grid, the search, and its own HTTP server (`POST /v1/route`), which needs no database |
| `njord-http` | What the HTTP servers share: the admin signature, the forwarded headers and the configuration document |
| `njord-enc-cron` | Nightly NOAA updater: diffs NOAA's catalog against `/v1/chart_editions`, bundles stale cells into `save/` |
| `njord-web` | The web UI: Leptos (client-side, `wasm32`) built with Trunk; depends on `njord-model` only |
| `xtask` (`njord-xtask`) | `cargo xtask <task>`: container image and Kubernetes deploy of the staging and production environments (staging unless `--env production`; dry run unless `--execute`) |
| `njord-testdata` | Locates the golden fixtures under `testdata/` for tests |

## Requirements

- A Rust toolchain (edition 2024)
- GDAL 3.8–3.13 (`brew install gdal` on macOS, `libgdal-dev` on Debian). The georust `gdal` crate is pinned to a
  commit with prebuilt bindings, so a plain `cargo build` works; no bindgen or libclang.
- The dev PostGIS from `chart_server_db/` (Podman)
- For the web UI: `rustup target add wasm32-unknown-unknown` and `cargo install --locked trunk`. Trunk downloads the
  matching `wasm-bindgen`, `wasm-opt` and the Tailwind CSS CLI on first use. MapLibre GL is vendored, so no npm.

## Configuration

`njord-server` takes the same configuration as the former Kotlin server:

1. **`<resources dir>/config/application.json`**: the base configuration. The resources directory is the server's
   first argument, [`crates/njord-server/resources`](crates/njord-server/resources), so the file is
   [`crates/njord-server/resources/config/application.json`](crates/njord-server/resources/config/application.json).
   The container image replaces it with [`deploy/k8s/application.json`](deploy/k8s/application.json).
2. **`CHART_SERVER_OPTS`**: an environment variable holding a JSON object merged over `application.json`. The merge is
   shallow, so an override replaces a whole top-level key (`regionExports` is replaced, not extended).

| Key | Meaning |
|---|---|
| `pgConnectionInfo` | PostgreSQL URL. The server creates and migrates the schema itself; the database needs the `postgis` extension |
| `host`, `port` | Listen address |
| `chartTempData` | Working directory for uploads (`save/`, `ingest/`), region archives and the tile cache |
| `webStaticContent` | Web UI build output, served for any path no route answers |
| `adminUser`, `adminPass`, `adminKey`, `adminExpirationSeconds` | Admin login and signing key |
| `shallowDepth`, `safetyDepth`, `deepDepth`, `debugTile` | Symbology |
| `chartIngestWorkers`, `enableIngestion` | Ingest worker pool. Enable ingestion in at most one process per `chartTempData` (or run one `njord-ingest` and none): a process that starts the workers frees an ingest lock left by one that was killed |
| `useTileCache` | On-disk tile cache (default `true`; the shipped `application.json` turns it off) |
| `enableRegionExport`, `regionExports` | Region `.mbtiles` archives to build after ingest (name, description, WKT coverage). `regionExports[].restricted` marks a licensed region: its archive holds the restricted charts within it, and every tile of it is encrypted. Every other region is public and its archive holds no restricted chart. `regionExports[].product` is optional: the store products the region is sold as (`title`, `description`, and `productIds`, each a store product id `key` with its `ttlGraceDays`), which the manifest reports and nothing else reads. `GET /v1/regions` lists a licensed region only when asked with `includeRestricted=true` |
| `enableRoutingGrid` | Whether the process that runs the ingest workers also builds the grid `njord-router` searches, in `chartTempData/routing` (default `false`; [automatic routes](docs/AUTO_ROUTE.md)) |
| `router` | The limits of `njord-router`: its port, how many searches run at once, their time and memory ([automatic routes](docs/AUTO_ROUTE.md#the-service)). Every key has a default |
| `regionKeyMaster` | The master secret the keys of licensed region archives are derived from: base64 of 32 random bytes, shared with the key issuer alone ([chart access control](docs/CHART_ACCESS_CONTROL.md)). Needed only by a process that exports regions, and only when a region is flagged `restricted`; such a process refuses to start without it |
| `chartAccessJwtSecrets` | The HS256 secrets shared with the key issuer, which mints region tokens: a JWT sent as `Authorization: Bearer` that opens the restricted charts in the tiles of the licensed regions it names, each until its own expiry ([chart access control](docs/CHART_ACCESS_CONTROL.md)). An array of strings; a token is honored when it verifies under any of them, so two are listed only while one is being replaced. Empty (the default), no token is valid. Njord verifies tokens and never mints one |
| `chartAccessJwtIssuer` | The `iss` a region token must carry. Absent, the issuer is not checked |
| `unRestrictedProducers` | The IHO producer codes (`DSID_AGEN`) whose charts are unrestricted. A chart from any other producer, or with none, is restricted: its features are served online to the admin, and to the holder of a region token in the tiles its regions lie in ([chart access control](docs/CHART_ACCESS_CONTROL.md)). Absent or empty, every chart is restricted; the shipped `application.json` lists `550`, NOAA. A changed list is applied to the stored charts at the next start, which also clears the tile cache and re-exports every region |

Logging uses `RUST_LOG` (default `info`), e.g. `RUST_LOG=njord_server=debug`.

## Running

```bash
# 1. Start the dev PostGIS (PostgreSQL on 6432; admin / mysecretpassword). The first start
#    creates the njord_rust database with PostGIS loaded (see chart_server_db/README.md).
podman machine start
cd chart_server_db && podman-compose up -d && cd ..

# 2. Build the web UI
trunk --config crates/njord-web/Trunk.toml build --release

# 3. Build and run the server
cargo run --release -p njord-server -- ./crates/njord-server/resources
```

The shipped `application.json` already points at the dev database (`njord_rust` on `localhost:6432`), the web UI
build (`./crates/njord-web/dist`, relative to the repository root) and `/tmp/njord`, so no override is needed when
running from the repository root. `CHART_SERVER_OPTS` overrides any of it:

```bash
CHART_SERVER_OPTS='{
  "pgConnectionInfo": "postgresql://admin:mysecretpassword@localhost:6432/njord_rust",
  "webStaticContent": "./crates/njord-web/dist",
  "chartTempData": "/tmp/njord_rust"
}' ./target/release/njord-server ./crates/njord-server/resources
```

The server listens on http://localhost:9000. `webStaticContent` can point at any directory with an `index.html` if
only the API is needed. A `FATAL: database "njord_rust" does not exist` in the container's log means `pb/` was
initialized by an older compose file that created `s57server` instead: stop the container, delete
`chart_server_db/pb/` and start it again.

### Web UI (`njord-web`)

`trunk build --release` (run in `crates/njord-web`) writes the static site to `crates/njord-web/dist/`; any server
serves it through `webStaticContent`. For development with rebuild on save, run the server on :9000 and

```bash
cd crates/njord-web && trunk serve      # http://localhost:8080, /v1 proxied to :9000
```

The ingest status WebSocket goes straight to :9000 when the page is on :8080.

### API documentation

The server describes its HTTP API as an OpenAPI 3.1 document at `/v1/openapi.json` and renders it
with Swagger UI at `/v1/api_docs/`, which is also the Control Panel's **API** tab. Both are
generated from the code: `#[utoipa::path]` on each handler in `crates/njord-server/src/handlers/`
and `utoipa::ToSchema` on the wire types (`njord-model`'s `openapi` feature, which only the server
enables). Every route is mounted through `utoipa_axum::routes!`, which refuses a handler without
that attribute, and `crates/njord-server/tests/openapi.rs` pins the path list and checks the
document's consistency. Signed routes take the admin signature: *Authorize* with the
`signatureEncoded` value `GET /v1/admin` returns. Swagger UI is the vendored copy
(`utoipa-swagger-ui`'s `vendored` feature), so the build needs no network, served through the
server's own page (`crates/njord-server/src/api_docs/`): no top bar, and the site's day, dusk and
night themes, by turning Swagger UI's dark mode on and mapping its palette onto the site's
colours when `swagger-ui.css` is served (`openapi::themed_stylesheet`). The dusk and night values
in `theme.css` duplicate `njord-web`'s `app.css` tokens; change both.

### NOAA update job (`njord-enc-cron`)

See [`crates/njord-enc-cron/README.md`](crates/njord-enc-cron/README.md). It talks to the server only through
`chartTempData/save/`, `GET /v1/chart_editions`, `GET /v1/admin` and `DELETE /v1/chart`.

### Ingest-only process (`njord-ingest`)

`njord-ingest <resources dir>` runs the ingest and region export workers without the HTTP server, with the same
configuration as `njord-server` (it ignores `enableIngestion`). The Kubernetes `njord-ingest-rs` Deployment runs it beside
`njord-chart-dep` pods that have `enableIngestion: false`.

A process that is killed in the middle of an ingest or a region export leaves the ingest lock held. The workers free it
when they next start, drop the interrupted upload and report it on the ingest status (upload it again); they do not
retry it, since an upload that kills the process would kill it on every start. This is why only one process may run
the workers on a `chartTempData`: a second one starting would abort the first one's work.

### Route search (`njord-router`)

`njord-router <resources dir>` answers `POST /v1/route` on port 9001, with the same configuration as
`njord-server`. It reads the grid that a process with `enableRoutingGrid` has built, and until there
is one it answers `unavailable`. See [automatic routes](docs/AUTO_ROUTE.md).

### Container

```bash
cargo xtask build              # prints the podman command (every task is a dry run by default)
cargo xtask --execute build    # builds ghcr.io/manimaul/njord:<date>-<git hash> from Containerfile
cargo xtask --execute deploy   # builds, pushes and releases to staging (the default environment)
cargo xtask --env production --execute promote   # gives production the image staging runs
cargo xtask help               # all tasks: secrets, nfs, build, push, apply, rollout, deploy, promote, render, ...
```

See [`deploy/k8s/README.md`](deploy/k8s/README.md) for the two environments, pushing and deploying. Never tag this image as
`ghcr.io/manimaul/njord-chart-server`; that repository holds the images of the retired Kotlin server.

### Debian package

See [`debpkg/README.md`](debpkg/README.md).

## Testing

### Unit and integration tests

```bash
cargo test --workspace                                         # round-trips testdata/ and conformance/golden/
cargo check -p njord-model --target wasm32-unknown-unknown     # the contract crate must build for the web UI
cargo clippy -p njord-web --target wasm32-unknown-unknown -- -D warnings
cargo tree -p njord-web -e normal | grep njord-                # only njord-web and njord-model
cargo clippy --workspace --all-targets -- -D warnings
```

The `njord-db` and `njord-server` tests need the dev PostGIS running. They only create and drop databases named
`njord_rust_*`.

| Variable | Effect |
|---|---|
| `NJORD_TEST_PG` | PostgreSQL server URL without a database name (default `postgresql://admin:mysecretpassword@localhost:6432`); the role must be allowed to create databases |
| `NJORD_RESEED=1` | Drop and reseed the shared `njord_rust_server_test` database |
| `NJORD_TESTDATA` | Fixture directory (default `testdata/`) |
| `NJORD_LAYER` | Check only these symbology layer keys, e.g. `NJORD_LAYER=BOYLAT cargo test -p njord-symbology -- --nocapture` |
| `NJORD_TILE_DUMP=1` | Write the decoded Rust tiles under the test's temp directory |
| `NJORD_RESTRICTED_CELLS` | A directory, outside the repository, of licensed S-57 cells to run `njord-server`'s `restricted_cells` test against. Unset, that test is skipped. The cells and anything derived from them are never committed |

### HTTP conformance suite

[`conformance/`](conformance/README.md) is a black-box Python suite that runs against a live server and compares it
with the goldens recorded from the former Kotlin server. Run the server as above, on a fresh database and with
`"useTileCache": true` (the goldens were recorded with the cache on), then:

```bash
cd conformance
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt     # Python >= 3.12
.venv/bin/pytest . --base-url=http://localhost:9000
```

The suite seeds the server through the upload API and waits for the region exports, so the first run takes a few
minutes. `--compare-url` diffs two live servers (e.g. `https://staging-njord.mxmariner.com` against
`https://njord.mxmariner.com`) instead of using the goldens.
