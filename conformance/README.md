# HTTP conformance suite

Black-box tests of the Njord HTTP/WebSocket API, written once in Python so they are independent
of both the Kotlin server and the Rust port. Nothing here imports from `server/`,
`shared/` or `crates/`; the only Njord-specific inputs are the fixture cells under
`testdata/fixtures/` (uploaded through the API) and, when present, the P-SY-7 style fixtures and
the P-TE-5 tile list under `testdata/`.

```sh
python3 -m venv .venv && .venv/bin/pip install -r requirements.txt                       # Python >= 3.12
.venv/bin/pytest . --base-url=http://localhost:9000 --record                             # record goldens from the Kotlin server
.venv/bin/pytest . --base-url=http://localhost:9000                                      # verify a server against golden/
.venv/bin/pytest . --base-url=http://localhost:9000 --compare-url=http://localhost:9001  # diff two live servers
.venv/bin/pytest . --base-url=https://njord.mxmariner.com                                # read-only verify of production
```

## Modes

| Mode | Selected by | What happens |
|---|---|---|
| **record** | `--record` | Every spec is fetched from `--base-url` (a **Kotlin** server) and written to `golden/<group>/<case>.json`. `port_only` tests are skipped. The Kotlin code is gone from this branch, so the goldens are frozen; re-recording needs a Kotlin server built from `master`. |
| **verify** | default | Every spec is fetched and compared with its golden. Fails on any difference, naming the JSON pointer. |
| **diff** | `--compare-url` | Every spec is fetched from both servers and the two masked responses are compared with each other; goldens are not touched. Read-only: mutating tests are skipped, because the two servers may share a database. When a Kotlin `--base-url` is diffed against a Rust `--compare-url` (both auto-detected), a spec's `port` block is applied to the Kotlin response first, so a decided divergence (D4, D8) is not reported as a difference. |

Options: `--golden-dir` (default `conformance/golden`), `--compare auto|exact|shape` (see below),
`--admin-user/--admin-pass/--admin-key` (default `admin`/`admin`/`changeme` from
`config/application.json` for a localhost target, `$NJORD_ADMIN_USER`/`$NJORD_ADMIN_PASS`/
`$NJORD_ADMIN_KEY` otherwise), `--allow-mutating` (refused for production: njord.mxmariner.com and its openenc.com mirror),
`--server-impl auto|kotlin|rust`, `--trust-forwarded`, `--skip-seed`.

## Layout

```
conformance/
├── conftest.py            options, session fixtures (client, signature, seeded, checker), marker handling
├── lib/
│   ├── client.py          requests.Session per server; admin login (GET /v1/admin basic auth); signed calls;
│   │                      raw uploads; verbatim-path requests for traversal probes
│   ├── engine.py          Spec -> capture -> record / verify / diff; golden file format
│   ├── mask.py            JSON-pointer masking, {BASE} normalisation, layer-id normalisation, shape(), differences()
│   ├── tiles.py           gunzip, mapbox_vector_tile.decode, canonical sort, tile maths
│   ├── ws.py              websockets.sync client for /v1/ws/enc_process; ordered WsMsg list
│   ├── sigs.py            admin signatures minted locally (HMAC-SHA256 over baseUrl‖date‖uuid)
│   └── seed.py            ingests testdata/fixtures through POST /v1/enc_save; waits for region exports
├── test_api_01_about.py … test_api_12_errors.py    one module per P-API row
├── test_api_13_change_reports.py    the change history routes (Rust only, `port_only`; docs/change_reports.md)
├── test_api_99_nuke.py    DELETE /v1/nuke, last because everything else needs the data; re-seeds
└── golden/<group>/<case>.json
```

A golden holds the request, its masking list, the comparison policy and the masked response:

```json
{ "request": { "method": "GET", "path": "/v1/regions", "kind": "json", ... },
  "masks": ["/*/archive", "/*/archiveSize", "/*/archiveSha256", "/*/createdAt"],
  "shape_depth": 3, "data_dependent": true, "volatile": false,
  "port": null,
  "expected": { "status": 200, "content_type": "application/json", "headers": {}, "body": [...] } }
```

`port` carries the Rust port's divergent expectation for an accepted Kotlin defect
([TEST_COVERAGE_AUDIT.md §3.1](../docs/TEST_COVERAGE_AUDIT.md#31-decisions-2026-10-30)), e.g.
`{"decision": "D8", "status": 400, "content_type": ""}`; it replaces the recorded fields when
`--server-impl` is (or auto-detects as) `rust`, and every field the port answers differently must
be in it (an empty response is `"content_type": ""`, and a `text` body that is empty is `""`, not
`null`). A `port` block may instead carry `body_patch`, a list of
`{"path": <JSON pointer>, "value": <JSON>}` that each set or add one member of the recorded body,
or `{"path": <JSON pointer>, "remove": true}` that each take one out, applied in order: the form
for a large body of which the port changes a few members, such as a style whose one layer differs.
In a list, `{"path": .., "insert": true, "value": <JSON>}` puts a member before the one at `path`, and
`{"path": .., "from": <JSON pointer>}` moves the one at `from` there. The blocks are defined in the test modules, so a re-record keeps them. A port body
too large to write inline lives in `port_bodies/`, with its own header saying how it was built
(D14's `geojson_existing_layer.json` comes from the seeded database through Kotlin's own query,
not from the Rust server), and so do the patches that are one per golden
(`style_ply_outline.json`, `style_name_labels.json`,
`style_soundings.json`, `style_hazards_and_contours.json`, `tile_ply_outline.json`,
`tile_isolated_danger.json`, `tile_rock_symbols.json`, `tile_safety_contour.json`,
`tile_mark_symbols.json`, and `style_s52_high.json`, `tile_s52_high.json` and `sprite_sheets.json` for
D25 to D39, `tile_signs.json` for D32, D34 and D36, `tile_limits.json` for D33, and `tile_labels.json` for D37 and D38).

Three `port` decisions are not Kotlin defects. D18 draws the depths in bands, one label each
(`docs/SOUNDING_DECLUTTER.md`). D17 takes the names of buoys, light floats, beacons,
daymarks and control points off the chart, so the port's style lacks their label layers. D16 is the port's chart access control
(`docs/CHART_ACCESS_CONTROL.md`), which the Kotlin server never had: a chart carries
`restricted`, a layer page its two totals, a `PLY` outline the prop `restricted` and a
conditional color in the style, and `GET /v1/geojson` is signed. The recorded Kotlin answers
stay in the goldens, and each of those differences is a `port` block. Tests that can only pass on the port are marked `port_only` and skipped
against a Kotlin server. Auto-detection reads `GET /v1/about/version`: the server is Kotlin unless
the body has `"implementation": "rust"`, or `version` is a Rust build's: `<date>-<git hash>`
(`2026-11-29-8ac4942a`), or the `2.0.0-rust` of a build made before 2026-11-29.

## Masking policy

Masks are JSON pointers (RFC 6901) with `*` matching every list index or object key, applied to the
parsed body before it is stored or compared; the server's external base URL is replaced by `{BASE}`
in every string. The mask list is stored in the golden, so a new volatile field is a visible,
reviewed decision rather than a silent skip. Masked today:

| Route | Masked | Why |
|---|---|---|
| `about/version` | every field | identifies the build |
| `admin`, `admin/verify` | `signature.*`, `signatureEncoded` | random nonce and clock |
| `feature/layer/*`, `feature/lnam/*` | `lastId`, `items[*].id`, `id` | database sequence values |
| `regions` | `archive`, `archiveSize`, `archiveSha256`, `createdAt` | change with every render |
| `cache` | whole body (`volatile`) | per-zoom counts depend on request history |
| `regions/{archive}` | bytes (`volatile`) | re-rendered archives differ; status and headers are compared |
| unknown routes, non-integer tile params | body (`html`) | the SPA index page of the deployment |
| `style/*` | layer-id counter | see "Kotlin behaviour pinned as observed" |
| ingest `CompletionReport` | `ms` | wall clock |
| every GeoJSON object (comparison only) | `null` members | Kotlin writes `"bbox": null`, `"crs": null`, `"id": null`; the port (georust `geojson`) omits them |

The last row is not a mask list entry: `engine.comparable_body` drops the `null` members of every
object whose `"type"` is a GeoJSON type (`Point` … `GeometryCollection`, `Feature`,
`FeatureCollection`) on **both** sides before comparing, in every JSON kind; RFC 7946 gives an
absent and a `null` member the same meaning. Nulls outside GeoJSON objects (`archive: null` in the
region manifest, a property whose value is `null`) are compared as usual. Goldens keep the nulls
Kotlin wrote.

Response **kinds** decide how a body is reduced: `json` (parsed, masked), `style` (plus layer-id
normalisation), `geojson`/`info` (features sorted by layer and `LNAM`, since the database returns
them in storage order), `tile` (decoded with `mapbox_vector_tile`, layers sorted, features sorted by
`LNAM`/props/type/geometry, encoder ids dropped; raw sha256 and size recorded, never asserted),
`bytes` (size + sha256), `text`, `html` (status and content type only).

## Comparison rules

Applied to both sides of every comparison (`engine.comparable_body`), so goldens recorded before a
rule existed compare the same as new ones:

- **Tile geometry** (`tiles.canonical_view`) is canonicalised for what carries no meaning in MVT:
  a closed ring, and a closed `LineString`, is rotated to start at its smallest vertex
  (lexicographic `(x, y)`; the closing vertex follows), the parts of a `MultiPoint`,
  `MultiLineString` and `MultiPolygon` are sorted, and so are a polygon's holes (the exterior ring
  stays first). An open line is never reversed or merged with another part.
- **Tile vertices within 0.5 px** (`tiles.tile_differences`, `tiles.PIXEL_TOLERANCE`, decided
  2026-10-30). Layers, `extent`/`version`, which features exist (paired by `LNAM`, else by their
  properties), each feature's type, properties and number of parts are compared exactly. Two
  drawings of a feature match when every vertex of each lies within 0.5 px of the other's polyline
  (a symmetric point-to-segment Hausdorff distance), so a vertex kept or dropped by simplification
  passes and anything visibly different fails. GEOS (Kotlin) and `geo` (Rust) simplify from
  different ring starts; the largest such difference on the fixture cells is 0.1 px. The same
  rule gates P-TE-5 in `crates/njord-server/tests/tiles.rs`.
- **`?info=true`** (`kind: info`): every feature's WGS84 geometry gets the same canonicalisation
  after its rings are **oriented** (exterior counter-clockwise, holes clockwise: `tiles.orient_rings`;
  Kotlin writes exteriors clockwise and the port counter-clockwise as RFC 7946 asks, and either is
  accepted, decided 2026-10-30) and its coordinates are **rounded to 7 decimals**
  (`tiles.INFO_DECIMALS`, about 1 cm, the precision of the S-57 source, `COMF` = 10⁷). Vertices made
  by the clip's boolean operations agree between GEOS (Kotlin) and `geo` (Rust) only to about 1e-11°.
- **GeoJSON `null` members** are dropped (see the masking table).
- JSON objects compare without regard to key order, and an integer equals the same float.


## Exact versus shape comparison

Two servers can only be byte-compared when they hold the same data. Each spec says whether it is
**data-dependent** (chart, catalog, editions, features, GeoJSON, tiles, region manifest). With
`--compare auto` (default) a data-dependent golden is compared **exactly** when the target's
`GET /v1/chart_editions` equals the recording's, and by **shape** otherwise: status, content type and
the structural skeleton (object keys, list element shape, scalar types) down to the spec's
`shape_depth`. Everything that is not data-dependent is always exact:

| Exact everywhere | Data-dependent (exact locally, shape against another catalog) |
|---|---|
| `about/s57objects`, `about/s57attributes`, `about/expectedInput`, `about/colors`, `about/colors/custom` | `chart?name=US5WA22M.000`, `chart_catalog`, `chart_catalog?name=` |
| `style/{depth}/{theme}[?c=]` for all 27 combinations, after `{BASE}` and layer-id normalisation | `chart_editions`, `feature/layer/*`, `feature/lnam/*` |
| `tile_json`, `content/*`, `icon/*`, `sector_svg/*` | `tile/{z}/{x}/{y}` (decoded), `tile/…?info=true` |
| every mutating route × {no, wrong signature} → 401; `admin` 401s; 405/404/CORS | `geojson?chart_name=…` (existing layer), `regions` manifest |
| `enc_save`, `chart`, `geojson` POST, `cache` DELETE, `regions` POST responses (local only) | |

So `pytest . --base-url=https://njord.mxmariner.com` runs the exact routes byte-for-byte and the data
routes by shape, because production holds the whole NOAA catalog; a local server seeded with the
three fixture cells compares everything exactly. `--compare exact|shape` overrides the automatic
choice. `volatile` specs (counts, archive bytes, the SPA page) are always compared by shape.

Diff mode (for example staging against production) applies the same rule
between the two live catalogs, so catalog drift shows up as a per-route failure of the data routes,
never as a false alarm on the exact routes.

## Markers

- `mutating` — changes server state (ingest, chart/geojson POST, cache DELETE, regions POST, nuke).
  Runs only when `--base-url` is localhost, or with `--allow-mutating` (refused for production's hosts; against staging it empties staging).
  Always skipped in diff mode.
- `signed` — needs an admin signature; skipped when no credentials are available.
- `port_only` — passes only on the Rust port (D2 traversal filename, D6 upload during ingest, D9, and
  every test of `test_api_13_change_reports.py`, a route the Kotlin server never had).
- `port_pending(reason)` — the reverse: a route not ported yet, **skipped** when the `--base-url`
  server is (or `--server-impl` says it is) the Rust port. Checked in `pytest_runtest_setup`,
  before fixtures. No test carries it since the write path was ported (2026-10-30); it stays for a future
  route that the Kotlin server grows first.
- `local_only` — `X-Forwarded-*` reflection, which a production proxy overrides (`--trust-forwarded`).

## Seeding and the P-API-8 ingest

The `seeded` session fixture checks `GET /v1/chart_editions` for `US5WA22M.000`, `US4ZZ01M.000`
and `US5ZZ02M.000` and, on a local server, ingests the missing ones through the API itself
(`lib/seed.py`: zip `testdata/fixtures/<cell>/*` as `ENC_ROOT/<cell>/…` — the cell's `.000` and
`.00N` files and, from a per-cell directory, every `.TXT` sidecar, whose names need not start with
the cell name (`US5WA22A.TXT` … `US5WA22D.TXT`; before 2026-10-30 they were left out and the chart
golden pinned `chart_txt: {}`); the synthetic cells share one directory and take only their own
files — `POST /v1/enc_save`,
follow `/v1/ws/enc_process` to the `CompletionReport`, `DELETE /v1/enc_save`). Data tests skip when
the real cell is absent and cannot be seeded; tests that need the synthetic cells skip when those
are absent (production never has them). `test_api_99_nuke.py` wipes everything last and re-seeds.

Ingests wait for the region export worker to go quiet before uploading and for every region to be
re-rendered afterwards (`seed.wait_for_exports_to_settle` / `wait_for_exports_after`): the Kotlin
server shares one lock between ingest and export and clears it without checking ownership, so an
upload during an export aborts the export and the export's cleanup then aborts the ingest (D6).

## Kotlin behaviour pinned as observed (candidate defects)

Recorded as the Kotlin server does it; none of these has a port decision in TEST_COVERAGE_AUDIT.md
§3.1 yet, so the goldens carry no `port` field for them:

1. **Style layer ids are not stable.** `Layerable.nextId` is never reset and `LayerFactory.layers`
   re-evaluates its lazy `Sequence` on every call, so `DEPARE_fill_1` becomes `DEPARE_fill_17` on
   the next style request. `lib/mask.normalize_style` rewrites the counter to the layer's ordinal
   among same-named layers (`DEPARE_fill#1`); layer order and everything else stay exact.
2. **`GET /v1/geojson?chart_name=&layer_name=` answers 404 for every layer that has features**
   while an unknown chart (zero rows) gets an empty `FeatureCollection`. `GeoJsonDao.fetchAsync`
   decodes its `row_to_json` rows into `geojson.Feature`, whose `id` is `String?` while the row's
   `id` is numeric and whose serializer rejects the row's extra `layer` key; the DAO retries exhaust
   (about two seconds of back-off) and the handler sees null. Reproduced on njord.mxmariner.com too.
3. **`GET /v1/style/{bad depth}/…` and `/{bad theme}` answer 500**, not the intended 404
   (`call.respond(NotFound, Any())` fails to serialise).
4. **An aborted ingest leaves `status.json` at its last progress message**: `IngestStatus.writeMsg`
   needs the lock the abort just lost, so `Idle` is never written and `/v1/ws/enc_process` reports a
   running ingest until the next `DELETE /v1/enc_save`.
5. **Unknown routes and non-integer tile coordinates answer 200 `text/html`** (the SPA index via
   Ktor's `unhandled` page), never 404; the audit's "non-integer stays 404" for D8 is actually this.
6. `CompletionReport.totalFeatureCount` (5163 for US5WA22M) exceeds the per-chart `items` count
   (5158): features whose insert returned 0 rows are counted in the total, not per chart.

The goldens record the build they came from in `golden/_recorded_build.json`; verify mode prints
a warning when the target runs another build, because the exact routes (style, sprites) then
legitimately differ. `api_04_charts/chart.json` alone was re-recorded on 2026-10-30 from
build `7ba2877` after the `.TXT` seed fix (only `chart_txt` changed); `_recorded_build.json` still
names the build the rest came from. Against `https://njord.mxmariner.com` (master `505032bc`, 2026-10-18) everything
passes except the 28 style and 4 sprite goldens recorded from this branch, which carries the
drying-height sounding style and a regenerated sprite sheet; they will pass once production runs
the same build, or when the goldens are recorded from production's build.

Already decided divergences recorded with `port` fields or `port_only` tests: D2 (traversal upload
filename), D4 (malformed signature → Kotlin 500, port 401), D6 (upload during ingest), D8
(out-of-range tile → Kotlin 200 empty tile, port 400).
