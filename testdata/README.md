# testdata

Golden fixtures recorded for the port from Kotlin to Rust. Every expected value in here was
produced by the **Kotlin** implementation, which has since been removed; the fixtures stay as the
Rust crates' regression tests. Fixture IDs (`P-SY-1`, `P-TE-5`, …) name the fixture groups in the
layout table below. `generator` headers name the Kotlin test that wrote each file; that code,
and the port plan that defined each ID in full (`docs/RUST_PORT_PLAN.md` §5), are in the git
history (`master`).

The Rust helper crate `njord-testdata` reads this directory, or `$NJORD_TESTDATA`.

## Layout

| Directory | Fixture IDs | Contents |
|---|---|---|
| `symbology/` | P-SY-1 … P-SY-9 | `pre_tile_encode/<KEY>.json` (one file per `Layerable`; non-uppercase keys under `custom_key/`), `pre_tile_encode_cell/<LAYER>.json` (every US5WA22M feature), `depth_bands.json`, `display_depths.json`, `light_description.json`, `light_number_format.json`, `attribute_helpers.json`, `natsur.json`, `style/<depth>_<theme>[_<custom>].json`, `sprites.json`, `svg_sector.json` |
| `geo/` | P-TE-1 … P-TE-5, LB-1 | `tile_system.json`, `mvt/<case>.bin` + `.json`, `ogr_geometry.json`, `filtered_props.json`, `base_map_scale.json`, golden tiles |
| `s57/` | P-IN-1 … P-IN-6 | `chart_insert.json`, `layer_counts.json`, `US5WA22M/features/<LAYER>.json`, `synthetic/<CELL>/features/<LAYER>.json`, `US5WA22M/db_state.json`, `update_cell/{dsid,changed_features}.json`, `natural_earth.json` (shapefile), `natural_earth_names.json` (layer name / scale tables) |
| `ws/` | P-IN-7 | `messages.json` — every `WsMsg` subtype |
| `db/` | P-DB-1, P-DB-3, P-DB-5, P-DB-7 | `schema.json`, `feature_queries.json`, catalog / editions tables, `retry.json` |
| `regions/` | P-RE-1 … P-RE-5 | `schema.sql`, `metadata.json`, `timestamps.json`, `manifest.json` |
| `admin/` | P-SEC-1, P-SEC-2 | `hmac_vectors.json`, `signature_vectors.json`, `verify_cases.json` |
| `security/` | P-SEC-3 | `paths.json` |
| `concurrency/` | P-CC-1, P-CC-3 | `lock_semantics.json` (D6 decision table), `cadence.json` |
| `enc_cron/` | P-EC-1 … P-EC-5 | `catalog_sample.xml` + `parsed.json`, `selection.json`, `bundle_layout.json`, `config.json`, `delete_orphans.json` |
| `frontend/` | — | `routes.json` — `NjordRoute` patterns and `RouteMatcher` behaviour, mirrored from the former `shared_fe` `RouteFixtureTest` |
| `fixtures/` | inputs | `US5WA22M/` (real NOAA cell with `.001`–`.004` updates and `.TXT` sidecars), `synthetic/` (two generated cells, see its README), `ne_110_extract/` (Natural Earth 110m coastline shapefile) |
| `tools/` | — | `make_synthetic_cells.py`, `trim_catalog.py` (input generators, need GDAL Python bindings) |

Empty directories hold a `.gitkeep` until their first fixture lands.

## Conventions

**Table fixtures** are one JSON object per file: a header followed by `cases`, a list of
`{ "input": …, "expected": … }`. They are table-driven on both sides.

```json
{
  "pins": "displayDepths: metres split into whole and tenths parts, drying heights keep their sign",
  "decisions": ["D1", "SY-1", "SY-2"],
  "generator": "SoundgTest.displayDepths",
  "source": "0.0..31.0 in 0.1 steps plus -0.1..-3.0",
  "cases": [
    { "input": 12.3, "expected": { "METERS": 12, "METERS_T": 3 } }
  ]
}
```

**Port divergences.** D2–D9 are accepted in Kotlin and fixed in the Rust port
([TEST_COVERAGE_AUDIT.md §3.1](../docs/TEST_COVERAGE_AUDIT.md#31-decisions-2026-10-30)). A case
where the two legitimately differ keeps the Kotlin value in `expected` and adds
`"port": { "decision": "D4", "expected": <corrected value> }`; the decision must also appear in
the header's `decisions`. The Rust tests assert `port.expected` when present. Conformance cases
that only pass on the port are tagged `port_only` and skipped against a Kotlin server.

D21 to D24 follow S-52 where Kotlin did not, after `docs/S52_ADHERENCE_AUDIT.md`: wrecks (D21), water without a
chart (D22), the depth contours and the safety contour (D23), and safe water and special purpose marks (D24). So do D25 to
D30, after the same audit: obstructions and rocks (D25), lights (D26), restrictions (D27), traffic, pipelines and unknown
objects (D28), the quality of a position (D29), and dates and the style's metadata (D30). D31 and D32 place the arrows of
traffic lanes and the other signs of areas on the server: the style has them on the points of the layer `SIGN`.
`symbology/pre_tile_encode*` has them as `port` blocks; `symbology/style/*` and `geo/tiles/*` were edited in
place. D33 takes the edges of charts out of the
outlines of areas, whose limits are then in the layer `LIMIT`, and D34 makes signs of the cautions too.
D35 fills areas with patterns, D36 makes signs of anchorages, cable areas and others, D37 places clearances and D38 the names of
waters and land, both in the layer `LABEL`. D39 gives wrecks, rocks and obstruction areas a symbol for the released apps in `SY`, with the
current one in `_SY`. The layers `SAFCON`, `SIGN`, `LIMIT` and `LABEL` in `geo/tiles/*` are therefore the port's, not Kotlin's.

D20 is a Kotlin defect found after the port: the two rock symbols were swapped
(`symbology/pre_tile_encode*/UWTROC.json` as `port` blocks, `geo/tiles/14_2619_5741` in place).

D19 is a Kotlin defect found after the port: the isolated danger symbol was drawn without regard to
the water around a hazard. `symbology/pre_tile_encode*` has it as `port` blocks. Those cases name no
depth areas, so none of them is an isolated danger; the obstructions in `geo/tiles/*` that changed
were edited in place.

D16, D17 and D18 are different in kind: none is a Kotlin defect. D18 is how the style declutters the
depth labels (`docs/SOUNDING_DECLUTTER.md`; `symbology/style/*`, edited in place). D17 is a deliberate change to the
style, which no longer labels buoys, light floats, beacons, daymarks and control points with their
names (`symbology/style/*`, edited in place). D16 is the port's chart access control
(`docs/CHART_ACCESS_CONTROL.md`), also a deliberate behavior change. The fixtures it touches
(`db/schema.json`, the `PLY` outline in `symbology/style/*` and in `geo/tiles/*`,
`regions/manifest.json` and `regions/timestamps.json`) had their expected values edited in place,
as [Verify](#verify) describes, and name `D16` in their `decisions`. `regions/mxt1_vectors.json`
is the one fixture no Kotlin code produced: the sealed-tile format is the port's, and its
vectors were written with libsodium so that njord and the readers outside this repository are
each checked against an implementation that is not their own.

```json
{ "input": "not-base64!", "expected": { "throws": "IllegalArgumentException" },
  "port": { "decision": "D4", "expected": false } }
```

**Binary fixtures** (MVT tiles, protobuf) are `<name>.bin` plus a `<name>.json` sidecar holding
the same header, `bin` (file name), `bytes` (count) and `decoded`, a readable view of the bytes.
The bytes are Kotlin's; the Rust tests compare the decoded view, because two correct MVT encoders
may legally order tags differently (P-TE-2). A binary fixture whose Kotlin bytes are an
accepted defect also carries `"port": { "decision": "D13", "decoded": <view> }`; the Rust tests
compare against `port.decoded` for it.

**Every fixture file carries a header naming the decision it pins**, because a fixture freezes
a bug as behavior unless the bug was decided on first. JSON files carry it as the top-level `pins` / `decisions` / `generator` /
`source` fields; XML and SQL files carry it as a leading comment; opaque inputs such as the S-57
cells carry a `README.md` sidecar in their directory. `decisions` lists the defect decisions
(`D1`–`D9`) and audit IDs (`SY-3`, `TE-1`, …) the expected values depend on, so a fixture whose
decision is later reversed can be found with `grep`. No fixture is frozen while a decision it
depends on is still open.

**Formatting**: two-space indented JSON, keys in the order the Kotlin serializer emits them,
`\n` line endings.

## Verify

The fixtures are frozen: with the Kotlin generators gone there is no regenerate mode. The Rust
tests only verify (`cargo test --workspace`, see [README.md](../README.md#testing); the database
tests need the dev PostGIS). A deliberate behaviour change edits the affected expected values (or
adds a `port` block) by hand, in the same commit as the code change, and the header's `decisions`
names why.

Inputs under `fixtures/` are regenerated with the scripts in `tools/`, which need the GDAL
Python bindings (`brew install gdal` / `python3-gdal`); both scripts are deterministic.

**GDAL version.** Fixtures whose values come out of the GDAL S-57 reader or GEOS geometry ops
(`s57/*`, `symbology/pre_tile_encode_cell/*`, `geo/ogr_geometry.json`, golden tiles) record the GDAL
release in their header `source`. They were generated on macOS with GDAL 3.13.1; a different GDAL
may move geometry vertices and fail those comparisons.

**Known Kotlin quirks pinned as behaviour** (see TEST_COVERAGE_AUDIT.md §3): `TileSystem.mapSize`
overflows `Int` from z19 (D10), so `geo/tile_system.json` records nonsense for z ≥ 19; style layer ids
depend on how many times the style was served, so `symbology/style/*` pins the first request of a
fresh `LayerFactory`.
