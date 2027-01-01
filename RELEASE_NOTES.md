# Release Notes

## Unreleased

- **Automatic routes: `POST /v1/route`** (`docs/AUTO_ROUTE.md`). A new service, `njord-router`, finds up to
  three clearly different routes between two positions for a draft and a height. It keeps clear of land,
  shoals, hazards, low bridges and closed areas. Only what a large scale chart shows to be too shallow
  closes a way: elsewhere it does its best, and says how much of a route is doubtful or uncharted. It takes
  the admin signature.
  - `njord-ingest` builds the grid it searches when `enableRoutingGrid` is on, and after a chart update
    draws only what changed. It is **off by default, on in staging and off in production**.
  - The image has the new binary. Nothing runs it until `cargo xtask --execute apply router`.
- **The fourteen high findings of the S-52 audit are fixed**, but for the zones of confidence, which are
  left out on purpose (`docs/S52_ADHERENCE_AUDIT.md`, decisions D25 to D34 in
  `docs/TEST_COVERAGE_AUDIT.md`).
  - Rocks and obstructions of known depth show it, in the danger symbol for that depth. Obstruction
    lines and areas have a danger outline and their depth. A doubtful depth no longer hides the danger.
  - An isolated danger stays on the chart when zoomed out past its `SCAMIN`.
  - Restricted areas, and the other areas with a restriction, show what is restricted: entry, anchoring,
    fishing and so on.
    Areas with the same restriction share a symbol where they meet.
  - Traffic lanes have their own arrow. Roundabouts, crossings and deep water routes have their symbols.
  - The server places those symbols, the ones of the other routes and precautionary areas, and the ones of
    restrictions, in the new tile layer `SIGN`. They stay within the limits of their area and off each
    other, whatever tiles and charts the area is on. An area too narrow for its symbol has none until the
    user zooms in.
  - The "!" and "i" of caution, military, incineration and sea-plane areas are placed the same way. Two
    cautions share a sign only when they say the same.
  - An area that goes on in the next chart is no longer outlined along the edge between the charts, where
    two charts drew one solid line. Its real limits are the new tile layer `LIMIT`. Clients with the old
    style ignore it.
  - The arrows of currents and calling-in points stay right on a chart that is not north up.
  - Lights: an obscured or faint sector is dashed, white-red and white-green lights are red and green, and
    floodlights, strip lights and directional lights have their own symbols.
  - Submarine pipelines are drawn, and an object of a class S-57 does not define is a question mark.
  - Positions of low accuracy are marked.
  - `GET /v1/style/{depth}/{theme}?date=YYYYMMDD` leaves out the objects that are not there on that day.
    Without `date` the style draws everything, as before.
  - The style's `metadata` states the depths it was drawn with (`njord:shallowDepth`, `njord:safetyDepth`,
    `njord:deepDepth`).
  - The web UI shows those depths and an overscale factor, and asks for the style of the day.
  - Fishing stakes (`FSHFAC03`) are drawn. Their image lay outside the sprite sheet.
  - **Tiles, style and sprites all change.** After the deploy, clear the tile cache and render each region
    again, as below. A client that bundles the style must fetch the style and the sprite sheets together.
    A client with the new style and an old region archive has no symbols in traffic lanes, the other
    routes, precautionary areas and areas with a "!" or "i" until it downloads the region again. A client
    with the old ones still draws the new tiles. There, wrecks and rocks of known depth and the areas of
    fish havens and foul ground keep a symbol, because the old style cannot write their depth (decision D39).
    It does show the new symbols of rocks, which were swapped, of isolated dangers, and of some buoys, beacons
    and lights, and draws a fish haven charted as a point as a danger circle. It has no restriction symbols, and
    strip lights, floodlights and spotlights are turned by 135° and a directional light's flare is not turned.
  - **The low accuracy marks need each chart ingested again**, because the quality of a position is read
    from the chart file. Everything else works with the charts already stored.
- **The server places the symbols and texts of areas and bridges** (`docs/SYMBOL_PLACEMENT_AUDIT.md`, decisions D35 to D38 in
  `docs/TEST_COVERAGE_AUDIT.md`). A client drew them again in every tile and on every chart, over limits and each other.
  - Anchorages, berths, cable areas, pilot boarding places, kelp, swept areas, dumping grounds, pipeline areas and others have one
    symbol each, within their limits, with their name, number or swept depth.
  - A clearance is written on its bridge or cable, once, and not at the end of it. **Where a higher clearance could be taken for that of a
    lower bridge beside it, it appears only on zooming in.** The lowest is always there first.
  - The name of a sea or an island is written once, at its roomiest place, and repeated only on a large one. A name no longer hides a shallow
    or medium sounding, nor, with north up, a rock, wreck, obstruction or pile.
  - Marine farms, sand waves and airports are filled with their pattern.
  - Clearances and names are the new tile layer `LABEL`.
  - **Tiles, style and sprites change**, so the deploy steps below hold here too. The style is about twice as large (14 KB compressed). With the new
    style and an old region archive, anchorages, cable areas, kelp, pilot boarding places, production areas and recommended tracks have no
    symbol until the region is downloaded again. The style of released apps draws the same as without these
    labels, repeats included.
- **The five critical findings of the S-52 audit are fixed** (`docs/S52_ADHERENCE_AUDIT.md`).
  - Wrecks: a wreck of known depth shows it, in the danger symbol for its depth. One deeper than
    `safetyDepth` used to look non-dangerous. A wreck of unknown depth and category is now drawn as
    dangerous. Wrecks charted as areas, which were not drawn at all, have a fill, an outline and their
    depth.
  - **Water without a chart is gray with a dash pattern, no longer the blue of safe deep water.** This
    changes how the map looks from afar more than anything else here.
  - Depth contours are drawn, and the safety contour stands out among them as a thicker line. It is the
    border of the water at least `safetyDepth` deep, so on a chart without that contour it is the next
    deeper one. It is the new tile layer `SAFCON`.
  - Safe water and special purpose buoys and beacons no longer take a lateral mark's symbol from their
    color.
  - **Both the tiles and the style change.** After the deploy, clear the tile cache and render each
    region again, as below. A client that bundles the style must fetch it again. Until both are
    renewed the safety contour, and the outlines and depths of wrecks, are missing.

- **The isolated danger symbol (`ISODGR01`) marks isolated dangers, as S-52 defines them**: an
  obstruction, rock or wreck no deeper than `safetyDepth` that lies in water at least that deep.
  - It used to go to every snag and stump, however shallow the water around it, and never to a rock.
    Most harbors lose nearly all of their magenta symbols, and those hazards get the ordinary symbol
    of their kind. Rocks and dangerous wrecks in deep water, which had an ordinary symbol, now get
    the magenta one, without a depth label.
  - The style is unchanged. **The tiles change, so what holds old ones must be renewed after the
    deploy**: clear the tile cache (`DELETE /v1/cache`), and render each region again
    (`POST /v1/regions?name=<region>`) for the apps to download.
- **An interrupted ingest no longer leaves a blank patch on the chart.**
  - A chart and its features are now stored in one step. The chart row used to come first, so an ingest
    that was aborted, failed or was killed in between left a chart without features, which hid the
    smaller-scale charts below it. The previous version of the chart now stays until the new one is
    complete.
  - An ingest that cannot read its lock file for a moment, as when the process is at its limit of open
    files, tries again for up to 10 seconds. It used to take that for an abort and skip charts.
  - A chart that already has no features is listed with an empty key in `GET /v1/chart_editions`, so the
    NOAA update job downloads it again on its next run.
- **The two rock symbols are no longer swapped.** A rock that is always under water is drawn as
  `UWTROC03` (a cross in a dotted circle), and one that covers and uncovers or is awash as `UWTROC04`,
  as S-52 has it. This changes the tiles too, so the renewal above covers it.
- **Fewer depth labels, and the shallower depth always wins.** The design is in
  `docs/SOUNDING_DECLUTTER.md`.
  - Depths deeper than `safetyDepth` keep more space around them, so fewer show until the user zooms in.
    A depth at or below it gives way only to a shallower sounding or a clearance label, and is placed
    before light descriptions and names. No depth label overlaps another.
  - A depth is one label. Its tenths (or feet, after fathoms) were a label of their own, so a crowded
    chart could show half a depth.
  - The conspicuous color now ends at `safetyDepth`, as S-52 has it, and not at `deepDepth`.
  - A light description that would collide tries other spots beside its light before it is hidden.
  - **The style needs the new `Roboto Bold/8192-8447.pbf`**, which holds the lowered digits. A client
    that bundles the style must fetch the style and that file together. Without the file, tiles with
    such a depth can fail to draw. The tiles are unchanged.
- **Buoys, light floats, beacons, daymarks and control points are no longer labeled with their
  names**, to declutter the chart. The style has no label layer for `BOYCAR`, `BOYINB`, `BOYISD`,
  `BOYLAT`, `BOYSAW`, `BOYSPP`, `LITFLT`, `BCNCAR`, `BCNISD`, `BCNLAT`, `BCNSAW`, `BCNSPP`, `DAYMAR`
  and `CTRPNT`. Light descriptions (`Fl G 4s4M`) stay, as does all of S-52's "Important text":
  clearances, bearings and radio channels. The tiles are unchanged and still carry `OBJNAM`, so a
  chart query shows the name. A client that bundles the style must fetch it again.
- **The database relay forwards without delay and has room to work.** Both `socat` addresses of
  `njord-db-relay` set `nodelay`, so a query or an answer that spans two packets no longer waits
  about 40 ms for a delayed acknowledgment, and the relay's limits are 500m of CPU and 64Mi (100m
  and 32Mi before). Applying it replaces the relay pods one node at a time, which drops the
  database connections open through each: njord's, regatta's and mxmariner.com's.
- **A build's version is its build date and commit**, `<UTC date>-<short git hash>`, as
  `2026-11-29-8ac4942a`. It is the `version` of `GET /v1/about/version` and of the OpenAPI
  document, in place of `2.0.0-rust`, and the tag of the container image, in place of
  `2.0.0-<git hash>`: `cargo xtask build` gives the image's server its tag as its version.
  `gitHash`, `gitBranch` and `buildDate` are unchanged. The conformance suite recognizes a Rust
  server by either form of version. The Debian package carries the same version, and the
  workspace's crates no longer declare one: `Cargo.toml` held `2.0.0`, which nothing reads now.
- **A region says what it is sold as, and the manifest lists licensed regions only on request.**
  Both are for the key issuer and its clients (`docs/CHART_ACCESS_CONTROL.md`, "The manifest:
  `product`" and "The manifest: licensed regions on request").
  - `regionExports[].product` is new and optional: a `title`, a `description` and `productIds`,
    each a store product id (`key`) with its `ttlGraceDays`. `GET /v1/regions` reports it as
    configured, and `null` for a region without one. Njord never acts on it. A product with no
    `productIds`, an empty key or a key listed twice stops the server at startup.
  - **`GET /v1/regions` now leaves licensed regions out.** `GET /v1/regions?includeRestricted=true`
    lists every region. A deployment with no region flagged `restricted` answers as before. A
    client that lists a licensed region today must add the parameter.
  - The web UI asks with the parameter, and staging's `REGION_XX` is sold as
    `region_xx`.
- **Staging has a licensed region, `REGION_XX`**, over the restricted test cells it holds.
  `cargo xtask` renders an environment's licensed regions after the public regions of
  `chart_server.yaml`, and production has none. `cargo xtask secrets` now refuses to run for
  staging without `NJORD_STAGING_REGION_KEY_MASTER`.
- **Chart access control, stage 1: restricted charts are served to the admin alone.** A chart is
  restricted unless its producer (`DSID_AGEN`) is listed in the new `unRestrictedProducers`
  configuration key, which the shipped configurations set to `[550]`, NOAA. **A deployment with
  its own `application.json` must add `"unRestrictedProducers": [550]` before it takes this
  release**, or every NOAA chart becomes restricted and is served to nobody but the admin.
  With the key set, every chart there today stays public and the release changes no data. The
  design of all three stages is in `docs/CHART_ACCESS_CONTROL.md`.
  - **`GET /v1/geojson` now needs an admin signature**, for every chart. Unsigned, it answers an
    empty 401. This is the one change a client of a public deployment can be broken by.
  - A restricted chart's features are left out of `/v1/tile` (and its `info=true`), of
    `/v1/feature` and of every region archive. Its coverage outline is still drawn, in `CHRED`,
    from the new `restricted` prop on each `PLY` feature. A request with a valid admin
    `signature` query parameter gets the restricted charts too, with `Cache-Control: private`;
    a signature that does not verify is ignored on these routes, never refused.
  - `GET /v1/chart?name=` reports `restricted`. A page of `GET /v1/feature/layer/{layer}` reports
    `totalUnrestricted` and `totalRestricted`, the layer's features in each kind of chart.
  - The schema moves to version 6: `charts.restricted`, and `chart_layer_counts`, the feature
    counts and id ranges per chart and layer that the totals are read from and that let a page
    skip the features of charts it may not serve. The migration classifies and counts
    what is already there; on a development database of 9.8 million features that took under 8
    seconds. Deploy with no ingest running: an older image that writes features against a
    migrated database leaves those counts stale (the rebuild statement is in the design
    document). A chart whose `DSID_AGEN` is not an integer stops the server at startup.
  - The tile cache keeps the tiles that draw restricted charts apart, under `tiles/restricted/`.
    `GET /v1/cache` counts the public tiles alone, and `DELETE /v1/cache` clears both.
  - A region flagged `regionExports[].restricted` stops the server at startup: an archive of
    restricted charts must be encrypted, which is stage 2.
  - The web UI's layer browser shows the two totals and says when features are left out; signed
    in, it lists them, the map draws the restricted charts, and the chart page says whether a
    chart is restricted.
- **Chart access control, stage 2: licensed region archives are encrypted.** A region flagged
  `regionExports[].restricted` is a licensed region. Its archive holds the restricted charts
  within it, and every tile blob is sealed after it is gzipped: XChaCha20-Poly1305 under a key
  derived (HKDF-SHA256) from the new `regionKeyMaster` secret and the archive's file name, in the
  `MXT1` blob format. The archive declares `njord:schema_version` 2, `njord:encryption` and
  `njord:key_id`. A public region's archive is unchanged, schema version 1, and holds no
  restricted chart. Njord stores no key and has no route that returns one; the key issuer
  derives the same key from the same master. `testdata/regions/mxt1_vectors.json` holds test
  vectors for the readers, written with libsodium.
  - `regionKeyMaster` is base64 of 32 bytes. A process that runs the region export worker
    refuses to start when a region is flagged `restricted` and the master is absent or the wrong
    size. `cargo xtask secrets` delivers it from `NJORD_<ENV>_REGION_KEY_MASTER`, optional.
  - `GET /v1/regions` reports `restricted` for each region, and `producerCodes`: the IHO
    producer codes of every chart drawn into the listed archive, `null` until the region is next
    exported. They are kept beside the archive as `<archive>.producers`.
  - A region's archives are the files named exactly `<region>_<timestamp>.mbtiles`. A region
    whose name begins another's no longer lists or prunes that region's archives, and a file
    with any other name in the region directory is no longer listed or pruned.
- **Chart access control, stage 3: region tokens.** A client that bought a licensed region shows
  the tile route a region token: an HS256 JWT in `Authorization: Bearer`, minted by the key
  issuer and verified by njord with one of the new `chartAccessJwtSecrets`, with no call to the
  issuer. Its `regions` claim names licensed regions, each with its own `exp`. A tile that
  intersects the coverage of a region the token still grants is drawn with its restricted charts
  and served with `Cache-Control: private`; every other tile is the public one. Njord mints no
  token and has no route that returns one.
  - **Every response of `/v1/tile` now carries `Vary: Authorization`**, the public tile included,
    so a cache never serves it to a token holder or the reverse. Nothing else changes for a
    deployment with no secret configured: no token is valid there.
  - A token that does not verify (tampered, expired, another secret, an `alg` other than
    `HS256`, a wrong `iss` when `chartAccessJwtIssuer` is set, malformed) is ignored, never
    refused. An entry naming an unknown or public region, or one past its `exp`, is dropped and
    the rest of the token still counts.
  - A token opens the tile route alone. `GET /v1/geojson` stays signed, and `/v1/feature` answers
    a token holder as it answers anyone.
  - CORS is unchanged: a preflight asking for `Authorization` is still an empty 403, so a browser
    client on another origin reaches njord through a proxy on its own origin.
  - A region flagged `restricted` whose coverage is not WKT stops the server at startup.
  - `cargo xtask secrets` delivers the secrets from `NJORD_<ENV>_CHART_ACCESS_JWT_SECRETS`,
    comma-separated and optional, and refuses one shorter than 32 characters.
- **`cargo xtask` deploys to staging by default.** The xtask now knows two environments, chosen
  with `--env staging|production` (default `staging`): namespace, host, database, role, relay
  port and NFS StorageClass come from the environment, and `NJORD_NAMESPACE`, `NJORD_DB`,
  `NJORD_HOST`, `NJORD_VERSION` and `NJORD_NFS_SIZE` are no longer read. Secrets are read from
  `NJORD_STAGING_*` or `NJORD_PRODUCTION_*`, never the unprefixed names. Images are tagged
  `<version>-<git hash>` and a tag is never pushed twice; `deploy` builds and releases to staging
  only, the new `promote` gives production the image staging runs, and `apply` keeps the image an
  environment already runs. Every rendered manifest is refused if it names another environment's
  namespace, host, database, role, relay port or StorageClass. Staging runs at
  `staging-njord.mxmariner.com`; `deploy/k8s/README.md` describes both environments and
  `docs/STAGING_ENVIRONMENT_PLAN.md` how staging was built.
- **The Kubernetes manifests moved to `deploy/k8s/` and describe both environments.**
  `deploy/mxmariner/` is now `deploy/k8s/`, and `openenc_mirror.yaml` is under
  `deploy/k8s/production/`. Memory sizes, autoscaler replicas, `chartIngestWorkers` and the cron
  schedules are per environment, and the new `staging.yaml` (`cargo xtask apply quota`) gives
  staging a negative PriorityClass and a ResourceQuota. The next release to an environment also
  changes its workloads: `njord-chart-dep` gets a readiness probe on `/v1/about/version`,
  `njord-ingest-rs` becomes a `Recreate` Deployment, images are pulled `IfNotPresent`, and
  `njord-walk-tiles` gets a memory request and limit. Production took these with its first
  `promote`, which also replaced the ReplicaSet its ingest ran as. A release now waits for both rollouts instead of deleting the ingest pod.
  `db_setup.sql` takes the database, role and password as `psql` variables, revokes `CONNECT`
  from `PUBLIC` and can set a connection limit.
- **A killed ingest no longer blocks ingestion.** A process that was killed in the middle of an
  ingest or a region export (out of memory, a lost node) left its id in the ingest lock, and
  nothing was ingested again until the ingest was reset by hand. The workers now free such a lock
  when they start, drop the interrupted upload and report it on the ingest status as an error
  asking for it to be uploaded again. At most one process may run the workers on a
  `chartTempData`: one `njord-ingest`, or one server with `enableIngestion`.
- **The conformance suite's `--allow-mutating` guard covers production only.** It compared
  `njord.mxmariner.com` as a substring, which also refused `staging-njord.mxmariner.com`. The
  host is now compared whole, and the `openenc.com` mirror of production is refused too.
- **The `VACUUM FULL` Job is gone.** `deploy/mxmariner/vacuum_job.yaml`, `cargo xtask apply vacuum`
  and `render vacuum`, and the `njord-db-url` Secret that existed only for that Job are removed.
  The Job was written for the one migration that rewrote every row of `features`; autovacuum
  handles the nightly updates. An existing `njord-db-url` Secret can be deleted.
- **API documentation.** The server publishes an OpenAPI 3.1 document at `GET /v1/openapi.json`
  and Swagger UI at `/v1/api_docs/`, generated from the route handlers and the shared wire types,
  with "Try it out" and an *Authorize* button that takes the admin signature. The Control Panel
  has a new **API** tab showing it. The page has no Swagger top bar and follows the Theme
  picker: day is Swagger UI's light look, dusk and night its dark mode in the site's colours.
- **Chart installer shows a result table.** When an ingest finishes, the installer tab shows a
  summary (charts and features installed against what the archive held, and the time taken as
  `H:MM:SS`), a table of the installed charts with their feature counts, and the cells that
  failed, instead of the completion message as text.
- **Ingest no longer holds every cell open.** The chart ingest used to open every `.000` cell in
  an upload to count its features and keep all of them open until each was installed, so its
  memory and open file descriptors grew with the archive: a 727-cell upload on a machine with a
  256-descriptor limit failed 270 charts with `Too many open files`, recorded only as
  "failed to open". Cells are now opened, counted and closed, then reopened for their install,
  so at most `chartIngestWorkers` are open at once, and a cell that will not open is recorded
  with GDAL's actual error message.
- **Dev database is created by the compose file.** `chart_server_db/compose.yaml` now creates
  `njord_rust` (with PostGIS) on its first start instead of the Kotlin-era `s57server`, and the
  shipped `resources/config/application.json` points at it (`localhost:6432`, with the dev
  password) and at `./crates/njord-web/dist`, so `cargo run -p njord-server -- ./crates/njord-server/resources`
  works from the repository root with no `CHART_SERVER_OPTS`. An existing `chart_server_db/pb/`
  was initialized with the old database: delete it to get the new one.
- **Change Report.** Every chart and base map change is now kept in a durable history
  (`change_events`, schema version 4) and shown in the Control Panel's new **Change Report** tab:
  the days with changes, 25 per page, and per day (250 rows per page) every chart or base map that was added
  (`New`), replaced (`Update`), removed (`Delete`) or failed (`Error`, with the message), with
  the signed change in its feature count and who caused it (`Admin` or `NOAA ENC Cron`).
  `DELETE /v1/nuke` records itself as a `Nuke` row and keeps the earlier history. The routes
  behind it, `GET /v1/change_reports?page=` and `GET /v1/change_reports/{date}?page=`, require
  the admin signature. Uploads carry a `<zip>.meta.json` sidecar into `save/` naming their cause,
  which `njord-enc-cron` writes for its bundles; its orphan deletes send `cause=noaa_enc_cron`.
  Days are UTC, and the browser shows beside each the span it covers in the viewer's own time
  zone, and each change's local date and time. A day's rows are newest first, and the five
  counts above them are toggles that hide or show that outcome's rows (`?outcomes=` on the
  route). See [docs/change_reports.md](docs/change_reports.md).
- **Rust.** The Kotlin/Native server and Kotlin/JS web UI are replaced by the Cargo workspace in
  `crates/` (`njord-server`, `njord-ingest`, `njord-enc-cron`, and the Leptos `njord-web`), and the
  Gradle build is gone. See [README.md](README.md); the port plan, `docs/RUST_PORT_PLAN.md`, is in the git history.
  The HTTP API, PostGIS schema, style JSON, `.mbtiles` archives and on-disk layout are unchanged.
  Resource files moved to `crates/njord-server/resources` and `crates/njord-enc-cron/resources`.
  The container image is now `ghcr.io/manimaul/njord` (`Containerfile`, a multi-stage `rust:` build
  whose runtime stage installs only `libgdal36`, `zlib1g` and `ca-certificates`). The `.deb` runs
  `/usr/lib/njord/njord-server` and depends only on `libgdal36` and `zlib1g`.
- **No pgbouncer.** The server and ingest processes pool their own PostgreSQL connections with
  sqlx (`MAX_DB_CONNECTIONS`, 10 per process) and connect to the database directly over TLS
  (`sslmode=require` is now supported). The Kubernetes pgbouncer sidecars and the
  `njord-pgbouncer-ini` / `njord-pgbouncer-userlist-txt` secrets are gone, `pgConnectionInfo`
  carries the password and points at `njord-db-relay:6432`, and the dev compose file no longer
  starts pgbouncer on 5432.
- **`enableRegionExport` config flag** (default `true`) — set `false` to stop the region export
  worker without stopping ingestion or the region manifest. Regions that go stale while it is
  off are rendered once it is re-enabled.

## 1.3

### Offline Regions: MBTiles Archives

Region export was rebuilt around **MBTiles**. A region is now a single `.mbtiles` file holding
pre-rendered vector tiles rather than a `.sqlite` file of raw features, so mobile clients render
from the same `TileEncoder` output the live server serves instead of re-deriving geometry on
device. The old `chart` / `feature` / `lnam_refs` / `feature_bbox` tables are gone.

- **Sparse tile pyramids** — candidate tiles are compiled per feature from its `[MINZ, MAXZ]` range
  capped at its chart's compiled-scale zoom, so overview charts yield shallow pyramids and detailed
  charts deeper ones. Tiles the encoder finds empty are never written.
- **Chart catalog inside the archive** — `charts` and `chart_tiles` tables ride along in the same
  file (invisible to MapLibre, which only reads `metadata` and `tiles`), giving devices the per-chart
  → tile edges needed to uninstall one chart without disturbing tiles another still needs.
- **World base map region** — a charts-free `WORLD` archive of Natural Earth base map tiles (z0–6)
  for areas with no ENC coverage.
- **Region manifest** — `GET /v1/regions` returns every configured region with coverage geometry,
  a label point, archive size, sha256, and creation time; entries appear before first export with
  null archive fields.
- **Resumable downloads** — region archive downloads support HTTP `Range` requests.
- **Automatic rebuilds** — regions are marked stale via a DB-assigned `ingested_at` rather than the
  S-57 edition date, so a re-ingested chart is always detected. Deleting a chart now clears the
  export state of every region containing it.
- **Region editor** — the web UI can draw and redefine region coverage areas directly on the map.

### Catalog-Driven NOAA Updates (`enc_cron`)

A new Kotlin/Native module replaces the one-line `curl OneDay_ENCs.zip` cron pod, which could only
ever see a 24-hour window and wrote partial zips straight into the ingest directory.

`enc_cron` streams NOAA's 52 MB ISO-19115 product catalog (7,229 cells) through a new `libexpat`
SAX binding, diffs it against `GET /v1/chart_editions`, and downloads only cells whose revision
actually changed — bundling them into complete zips before handing them to the ingester.

- **New `/v1/chart_editions` endpoint** — every chart's revision key as `"<UPDN>:<UADT>:<ISDT>"`,
  keyed by chart name. `DSID_EDTN` is deliberately excluded: GDAL overwrites it from the last
  applied update file, and NOAA publishes `0` for some cells, which would re-download them forever.
- **Withdrawn charts** — cells NOAA no longer publishes are reported and deleted.
- **`ZipWriter`** — added to `libzip` for bundling fetched cells.

### Database

- **Versioned migrations** — `DbMigrations` now applies numbered revisions in order under a
  distributed lock, stamping each into `meta_data` so a failure resumes rather than replaying.
  Migrations can carry a Kotlin action for backfills that don't fit in one transaction.
- **Connection pooling** — `PgDataSource` previously opened a fresh TCP socket via `PQconnectdb` for
  *every* query. With region export issuing one query per chart plus two per candidate tile, that
  meant thousands of connect/disconnect cycles per export. Replaced with a bounded pool (10
  connections) with health-checked checkout.
- **Index audit** — dropped redundant `charts_idx` / `features_idx` (already covered by each primary
  key), replaced `features_layer_idx` with `(layer, id)` to serve the layer page's keyset pagination,
  and added an expression index on `props->>'LNAM'`.

### Rendering

- **Decluttered soundings** — depth labels no longer overlap: collision is enabled with a sort key on
  `METERS`, so shallower (more safety-critical) soundings win when labels collide.
- **Scale-derived zoom** — chart display zoom is computed from `DSPM_CSCL` and center latitude.
- **PLY excluded at z10+** — chart coverage boundaries stop drawing once you're zoomed in past them.
- **`promoteId` on TileJSON** — feature state now works against real feature ids in MapLibre.

### Breaking Changes

- **`charts.name` is now the primary key** — the surrogate `charts.id` is gone, and
  `features.chart_id` is now `features.chart_name`. Applied automatically by DB migration 3, which
  backfills existing rows in place; on a large database expect a long startup, and run
  `VACUUM FULL features;` afterwards to reclaim the bloat.
- **Charts are addressed by name over HTTP** — `/v1/chart` and `/v1/chart_catalog` no longer accept
  an `id` parameter (use `name`), and `/v1/geojson` takes `chart_name` in place of `chart_id`.
- **`ChartCatalog.nextId` is now `nextName`** — catalog paging uses the chart name as its cursor.
  `ChartItem` no longer carries an `id`.
- **Region archives changed format** — `.sqlite` → `.mbtiles` with a new internal schema. Clients
  built against the 1.2 archive layout must be updated; existing archives should be regenerated.

`/v1/chart_editions` is unchanged; `enc_cron` already keyed on chart names.

### Bug Fixes

- **TOPMAR associations were silently empty** — no insert ever populated `features.lnam_refs`, so the
  GIN index backing topmark association lookups was empty and every lookup returned nothing. Fixed at
  insert, with a batched backfill for existing rows (migration 2).
- **Connection exhaustion during region export** — `Dao` retried from *inside* `conn.use { }`, leaving
  failed connections open and stacking up to 7 deep; combined with the lack of pooling this could blow
  past `FD_SETSIZE`. Retries now close the connection before the next attempt.
- **Stuck migration lock** — a crashed instance could leave the distributed migration lock held,
  blocking every subsequent startup.
- **Broken frontend routing** — fixed UI errors from the route matcher and debug tile rendering.

### Web UI

- **Reusable router** — routes are now declared once in a `NjordRoute` registry with a shared matcher
  and typed path parameters, replacing per-page ad-hoc parsing.

### Operations

- **Nuke endpoint** — signature-guarded `DELETE /v1/nuke` truncates all charts, features, and base
  features, and clears rendered region archives.

### Build & Dependencies

- Dependency versions moved to a Gradle version catalog (`gradle/libs.versions.toml`).
- Kotlin 2.3.20 → **2.4.10**, Ktor 3.4.0 → **3.5.1**, Compose 1.10.0 → **1.11.1**,
  kotlinx.serialization 1.10.0 → **1.11.0**.
- New modules: `enc_cron`, `libexpat`.

### Documentation

- `docs/NOAA_ENC_UPDATE_CRON.md` — catalog-driven update design and measurements.
- `docs/CHART_ACCESS_CONTROL.md` — plan for gating restricted chart data.
- `docs/region_render_opt.md` — region render optimization notes.

---

## 1.2

### New Features

- **Light sectors** — Lights now render sector geometry showing the angular coverage and color of each sector
- **Region export for mobile** — Post-ingestion export of SQLite archives per geographic region for offline chart rendering on mobile clients (`libsqlite` module)
- **Feature bounding box export** — SQLite region exports include per-feature bounding boxes to support spatial indexing on mobile
- **ENC URL ingestion** — New endpoint (`EncUrlHandler`) to trigger ingestion directly from a remote ENC URL
- **Auto external URL detection** — Server automatically detects its external URL, removing the need to configure it manually
- **NOAA daily update cron** — Kubernetes cron job for automated daily NOAA ENC ingestion

### New S-57 Layers

40+ new object class layers including: ADMARE, ACHPNT, CONZNE, COSARE, CUSZNE, DRGARE, DRYDOC, EXEZNE, FSHZNE, GRIDRN, HRBARE, HRBFAC, LNDELV, LOCMAG, MAGVAR, MCOVR, MCSCL, MNPUB, MNSYS, MQUAL, MSDAT, MSREL, MVDAT, PIPOHD, PIPSOL, RADSTA, RAILWY, RAPIDS, RDOSTA, ROADWY, RSCSTA, SBDARE, SLOTOP, SMCFAC, SPRING, TESARE, TIDEWY, TSFEB, UWTROC, VEGATN, WATFAL, WATTUR, WRECKS

### Bug Fixes

- Fixed ingestion memory leak
- Fixed TSEZNE transparency (semi-transparent fill per S-52 `AC(TRFCF,3)`)
- Fixed light sector colors for day/dusk/night display modes
- Fixed daily cron job scheduling
- Fixed ingestion to process one zip file at a time (prevents concurrent ingest conflicts)

### Packaging & Deployment

- Debian packages for Linux x64, ARM64, and Raspberry Pi
- macOS development documentation and build support

---

## 1.1

### Performance Improvements

- **Tile caching** — MVT tiles are now cached, eliminating redundant PostGIS queries for repeated tile requests
- **Batch DB queries** — Replaced N+1 query pattern with a single batched `ANY($2)` query
- **Composite index** — Replaced `INT4RANGE` z_range column with `z_min`/`z_max` integer columns and a composite B-tree index for 5–20x faster feature lookups
- **`ST_ClipByBox2D`** — Replaced `ST_Intersection` with the faster clip function for tile envelope clipping
- **HashMap layer dispatch** — O(1) layer lookup replaces O(n) linear scan over 100+ layer instances
- **PGBouncer** — Connection pooling support

### ⚠️ Breaking Change: Database Schema

Version 1.1 introduces an incompatible database schema change. Adopters upgrading from 1.0 must start with a **fresh database** — existing data cannot be migrated. Re-ingest your S-57 chart files after upgrading.

---

## 1.0

Initial release.

- S-57 layer coverage: 100+ object classes implemented (navigation aids, buoys, beacons, depths, lights, traffic separation zones, infrastructure, coastal features, and more)
- MVT tile serving backed by PostGIS
- Web UI with MapLibre GL frontend
