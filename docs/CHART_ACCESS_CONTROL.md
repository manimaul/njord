# Support for license-encumbered cartography

Status: all three stages below are built (stage 1 on 2026-11-24, stages 2 and 3 on 2026-11-25)
and were proven locally on 2026-11-28
([All three stages, proven locally](#all-three-stages-proven-locally)). Staging has run all
three since 2026-11-29, image `2026-11-29-bfea5bf6`
([Staging: one release of all three stages](#staging-one-release-of-all-three-stages)).
Production runs an image without them.
Region products, the store product ids a licensed region is sold as
([The manifest: `product`](#the-manifest-product)), and listing licensed regions only on request
([The manifest: licensed regions on request](#the-manifest-licensed-regions-on-request)), were
planned and built on 2026-12-03, and staging has run them since that day, image
`2026-12-03-2949b638`. Production runs an image without them.
The code references were audited against the Rust workspace (`crates/`) on 2026-11-24, before
stage 1, so "What the code does today" describes the code stage 1 started from. Every chart in
production is a NOAA chart, which is unrestricted. Staging also holds 30 restricted test cells
and a licensed region for them, `REGION_XX`, since 2026-12-03
([The first restricted cell, in staging](#the-first-restricted-cell-in-staging)). Staging takes
the three stages in one release, a restricted chart is proven there, and production is promoted
once, as the last step. **No restricted chart is ingested in staging or production before all three stages run
there.**

## Context

Njord ingests and serves cartography that is in the public domain in the United States. It was
designed for NOAA Electronic Navigational Chart (ENC) data, which NOAA dedicates to the public
domain (https://nauticalcharts.noaa.gov/data/data-licensing.html). Njord has no support for
license-encumbered data: every chart's S-57 feature data is served to anyone who asks.

This document describes how njord serves such data only to authorized users, while leaving
authentication and authorization to a separate server. Njord stays stateless about users: it
verifies an entitlement claim attached to a request and never manages accounts.

Licensed data leaves njord by two paths, each with its own gate:

- **Online** (`/v1/tile` and the other routes that return feature data): a restricted chart's
  features are refused unless the request carries an admin signature, or a token that names an
  unexpired licensed region the tile lies in.
- **Offline region archives** (`/v1/regions/{archive}`): njord encrypts every tile of a licensed
  region when it exports it, and a separate key issuer gives the key to purchasers. Njord's part
  is in [Offline region archives](#offline-region-archives). The whole design (key issuance,
  device key storage, expiry) is MX Mariner's
  `docs/explorations_unimplemented/restricted_charts.md`.

A chart's coverage outline and its metadata stay public on both paths.

## Order of work

The three stages are steps of the work, not releases. The order is:

1. **All three stages are built and proven locally**, on the tests and on a local build whose
   database holds real restricted charts ([Verification](#verification)). Nothing is released
   while any of them is unfinished.
2. **Staging takes all three in one release.** Until then staging runs an image without this
   work.
3. **A restricted cell is ingested in staging** and proven on every path, with MX Mariner's
   part working against staging.
4. **Production is promoted once, last** ([Production is last](#production-is-last)), and gets
   its own restricted cells after that.

**No restricted chart is ingested in staging or production until all three stages run there.**
Stage 1 alone would refuse a restricted chart's features to everyone but the admin, and that is
not the bar: a licensed chart is ingested only where its whole delivery exists, the encrypted
archive and the token as well as the refusal. Staging and production held only NOAA charts
when the stages were released to staging, all unrestricted, so no release had to protect data
that was already present. The only restricted charts anywhere before step 3 were in the local
development database, which is where the restricted paths were first proven.

The stages:

1. **Restriction, refusal and admin access.** The `unRestrictedProducers` configuration, the
   `charts.restricted` column, every route that returns feature data refusing restricted charts
   to a request without an admin signature, and the tile cache keyed by what a request may see
   ([Configuration](#1-configuration) to
   [The coverage outline's color](#8-the-coverage-outlines-color), without the token half of
   [Request access](#6-request-access)). No token exists yet, so the admin is the only one who
   sees a restricted chart online. The export leaves restricted charts out of every public
   region's archive, tiles and catalog both.
2. **Encrypted archives.** A region's `restricted` flag taking effect, the licensed region's
   chart set, the sealed blobs and `producerCodes`
   ([Offline region archives](#offline-region-archives)). Requires stage 1.
3. **Region tokens.** JWT verification as a second source of what a request may see
   ([Request access](#6-request-access), [Clients](#9-clients)). Njord's CORS rules do not
   change: a browser client on another origin sends its token through a proxy on its own origin.
   Requires stage 1. Offline archives do not need it.

### What the release changes for the charts there today

Every chart's producer is 550, and `unRestrictedProducers` is `[550]`, so every chart stays
unrestricted and the release is a no-op for the data, apart from the API changes listed here.

**Each environment's configuration must hold `"unRestrictedProducers": [550]` when the release
reaches it**: staging's at its deploy, production's at its promote. A chart is restricted
unless its producer is listed, so a configuration without the key turns every chart into a
restricted one, served to nobody but the admin ([1. Configuration](#1-configuration)).

Each environment takes all three rows at once: staging at its one deploy, production at its
promote.

| Stage | What changes for the charts already there |
| --- | --- |
| Stage 1 | Migrations 5 and 6 take the schema to version 6. They add `charts.restricted` and set it false for every chart, since each one's producer is listed, and add the `chart_layer_counts` table, filled from the features already there (under 8 seconds for 9.8 million features on a development database). The startup reconcile changes no row, so no tile cache is cleared and no region is re-exported. `GET /v1/chart?name=` reports `restricted: false`. A page of `GET /v1/feature/layer/{layer}` gains its totals, with `totalRestricted` 0. A `PLY` outline gains `restricted: false` and keeps its color. An unsigned `GET /v1/geojson` is now a 401: the one change that is not an added field |
| Stage 2 | Every region stays public and its archive keeps today's layout. `GET /v1/regions` gains `restricted: false` on every region, and `producerCodes`: `null` until a region is next exported, then `[550]` for a chart region and `[]` for `WORLD`, which draws no chart. A file in the region directory whose name is not `<region>_<timestamp>.mbtiles` is no longer listed or pruned as an archive |
| Stage 3 | Every tile response gains `Vary: Authorization`. Nothing else changes: no token exists until the issuer holds one of `chartAccessJwtSecrets` |

A tile cached before the release has no `restricted` property on its `PLY` outlines. The style
draws a missing value as it draws `false`, so the cache need not be cleared for the release.

MX Mariner's apps, backend and web are unaffected by all three. They call neither `/v1/geojson`
nor `/v1/feature`, and their parsers of `/v1/regions` and `/v1/chart` ignore unknown keys.

### The first restricted cell

A restricted cell is ingested only when all of this is true in the environment it goes to.
That rule has no exception for a partly built system: with one stage missing, the cell waits.
Staging's comes first, while production still runs today's image. Production's follows its
promote ([Production is last](#production-is-last)).

1. All three stages are deployed.
2. The cell's producer code is not in `unRestrictedProducers`. Nothing is configured for that: a
   chart is restricted unless its producer is listed.
3. A new region is defined to hold the producer's charts offline, flagged `restricted`
   ([Which charts and which regions](#which-charts-and-which-regions)), and `regionKeyMaster` is
   set for the process that exports and held by the key issuer. No region defined today is
   flagged, and none is changed.
4. `chartAccessJwtSecrets` holds a secret the key issuer mints with.

The first two protect the data, and the second holds with no action. Without the third the
chart is in no archive, and without the fourth only the admin sees it online; neither exposes
it.

### Production is last

Production is promoted once, when everything else is done. The promote
(`cargo xtask --env production --execute promote`) gives production the image staging runs, so
production goes from today's image to all three stages in one step.

**Before the promote**, all of this is true:

1. The three stages are deployed to staging, in its one release, and left staging's NOAA charts
   served as before.
2. A restricted cell is in staging and behaves as designed on every path: the anonymous tile,
   the admin's tile, a token holder's tile, the feature routes, and a licensed region's
   encrypted archive.
3. MX Mariner's part works against staging ([Work outside njord](#work-outside-njord)): the key
   issuer derives the key of a staging archive and the apps open it, and a token it mints shows
   the chart online.
4. Production's configuration holds `"unRestrictedProducers": [550]`.
5. Every production chart carries `DSID_AGEN` as the integer 550, so migration 5 classifies each
   as unrestricted and the startup reconcile has nothing to stop on. That held on 2026-11-24
   for all 7,266 charts, read through `GET /v1/chart?name=`. It is checked again before the
   promote.
6. No ingest is running in production
   ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)).

**The promote** applies migrations 5 and 6 and the three rows of
[What the release changes](#what-the-release-changes-for-the-charts-there-today) together.
For production's charts it is a no-op, apart from the API changes in those rows. The unsigned
`GET /v1/geojson` 401 reaches production only then.

**After the promote**, production gets its licensed region and its first restricted cell, by
the same list as staging's ([The first restricted cell](#the-first-restricted-cell)).

**Until staging's release, staging and production run images without this work**, so a fix that
has nothing to do with it is released as usual. **From staging's release on, a promote is the
only way production gets a new image, and it brings all three stages with it.** A production fix
that cannot wait for the last step therefore takes them too. That is safe for production's
data, because the stages are a no-op for unrestricted charts, provided production's
configuration already holds `"unRestrictedProducers": [550]`. It is not the plan, and it is the
reason that key goes into production's configuration before staging is deployed.

### Rollback

`Db::migrate` accepts a schema newer than the one a binary knows, so an image from before stage 1
starts on a version 6 database, ignores `charts.restricted` and serves every chart's features to
anyone.

- **Before an environment's first restricted cell is ingested**, that is harmless there: every
  chart is public, and the older image serves what it always served. It does not keep
  `chart_layer_counts` current, so after rolling forward again the table is rebuilt
  ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)).
- **After it, rolling that environment back below stage 1 is not supported.** A defect is fixed
  by a new release, never by deploying an older image.
- Staging reaches that point first, with its restricted cell. Production reaches it only after
  its promote, so until production's own first restricted cell its promote can be undone.

### Work outside njord

Njord's three stages need this from MX Mariner. Its offline half (the decryptor, the key
endpoint, the apps' key storage) is in `restricted_charts.md` §15. All of it is tested against
staging (`staging-njord.mxmariner.com`), once staging runs the three stages, and before
production is promoted.

- **The key issuer reads each licensed region's products from the manifest**, and holds no
  mapping of its own ([Interface with the key issuer](#interface-with-the-key-issuer)).
- **The key issuer mints tokens with one of `chartAccessJwtSecrets`**, and replaces a secret in
  the order given there.
- **MX Mariner's web app needs a proxy on its own origin** before it can show a licensed chart
  online. It reads `njord.mxmariner.com` directly today, and njord allows no cross-origin
  `Authorization` ([Clients](#9-clients)). The native apps need none.

## What the code does today

These are the facts the plan builds on.

- **Charts are keyed by name.** `charts.name` (`DSID_DSNM`, such as `US5WA22M.000`) is the
  primary key, and `features.chart_name` references it. There is no numeric chart id.
- **The producer is already stored.** `charts.dsid_props` is the cell's `DSID` record as JSONB,
  and `DSID_AGEN` in it is a JSON number: the IHO producer code of the hydrographic office that
  produced the cell (550 in the NOAA fixtures).
- **One function decides which charts a tile draws.** `chart_inputs` in
  `crates/njord-server/src/tile_encoder.rs` asks `Db::find_chart_info` for the charts whose
  coverage intersects the tile, smallest scale first, and fetches the features of those that pass
  `eligible` (`0 ≤ chart.zoom ≤ z`). `add_charts` then draws each eligible chart and subtracts its
  coverage from the area still to fill, so a smaller-scale chart never paints under a larger-scale
  one. Every intersecting chart, eligible or not, contributes its coverage boundary to the `PLY`
  layer, with no properties.
- **Three entry points share that function.** `tile` (`/v1/tile/{z}/{x}/{y}`), `info` (the same
  route with `info=true`) and `archive_tile` (the region export).
- **The tile cache is keyed by `z/x/y` alone.** `TileCache`
  (`crates/njord-server/src/tile_cache.rs`) stores `<chartTempData>/tiles/{z}/{x}/{y}.mvt`. Only
  the tile handler reads and writes it; `info` and the region export never touch it. `counts`
  (`GET /v1/cache`) counts the files under each directory whose name is an integer.
- **HMAC-SHA256 is already a dependency.** `crates/njord-server/src/signature.rs` signs and
  verifies admin signatures with the `hmac`, `sha2`, `subtle` and `base64` crates, and compares in
  constant time.
- **A request extractor guards the admin routes.** `Signed`
  (`crates/njord-server/src/handlers/mod.rs`) rejects a request without a valid admin signature.
- **CORS allows one request header.** `ALLOW_HEADERS` in `crates/njord-server/src/cors.rs` is
  `Content-Type`; a cross-origin preflight asking for `Authorization` is answered with an empty
  403.
- **The region export** (`crates/njord-server/src/regions/export.rs`) takes the charts whose
  coverage intersects the region (`Db::find_charts_in_region`), writes them as the archive's
  `charts` catalog, derives the candidate tiles and the `chart_tiles` edges from those charts'
  features, renders each candidate with `archive_tile`, and stores it gzipped. An archive is named
  `<region>_<yyyy-MM-ddTHH-mm-ss>.mbtiles` in the server's local time. The manifest
  (`Regions::manifest`, `GET /v1/regions`) is rebuilt from the archive directory on every call and
  lists each region's newest archive; the two newest are kept on disk (`Regions::MAX_ARCHIVES`).
- **A region is a name and a polygon.** `regionExports[].name` identifies it in the manifest and
  in archive file names, and `regionExports[].coverage` is its WKT polygon, which
  `Regions::manifest` already parses (`wkt_geometry` in `crates/njord-server/src/regions/mod.rs`).
- **A region is re-exported when a chart in it is written.** `Db::region_needs_rebuild` compares
  each intersecting chart's `ingested_at` with the region's `region_export_state.exported_at`.
  Deleting a chart, and `POST /v1/regions?name=`, clear that state.
- **Secrets are configuration keys.** `adminKey` and `adminPass` arrive in the same JSON as every
  other setting (`application.json` with `CHART_SERVER_OPTS` merged over it), delivered by
  `cargo xtask secrets`.

## Decisions

- **Auth transport.** A signed JWT issued by the external server and verified locally. Tile
  requests come in bursts of dozens per pan or zoom, so a network call per tile is ruled out.
- **A chart is restricted unless its producer is listed.** Njord is configured with the IHO
  producer codes whose charts are unrestricted (`unRestrictedProducers`, which holds NOAA's 550).
  A chart whose `DSID_AGEN` is in that list is public. Every other chart is restricted, a chart
  with no `DSID_AGEN` among them. A cell from a producer nobody configured is therefore
  protected the moment it is ingested, and publishing a producer's charts is a deliberate change
  to the configuration. There is no per-chart admin switch.
- **Access is two links.** A user holds regions, each until its own expiry. A region holds
  restricted charts. The key issuer owns the first link, because it knows who bought what and until
  when. Njord owns the second, because it knows what a region contains. The token carries only
  the first: region names with an expiry each. It names no producer, chart or tile.
- **A licensed region holds every restricted chart.** That is what a region's `restricted`
  boolean means, online and offline. There is no per-region list of producers, so two licensed
  regions always show the same charts in a tile they share.
- **Online, a region is a place.** A token's region applies to the tiles its coverage
  intersects, at every zoom, and nowhere else.
- **Each region in a token expires on its own.** A user's regions were bought at different
  times, so one token-wide expiry cannot describe them.
- **The admin sees everything.** A request with a valid admin signature may see every restricted
  chart, on every route that returns feature data. The admin already ingests the source cells
  and downloads the archives.
- **`GET /v1/geojson` is admin only.** It requires an admin signature for every chart, public or
  restricted. It returns a chart's source features unclipped and unstyled, and no viewing path
  needs it.
- **`GET /v1/feature` is public, without the restricted charts.** It requires no signature. The
  features of restricted charts are left out of its responses unless the request carries a valid
  admin signature. A page of a layer also reports, to every request, how many of the layer's
  features are in unrestricted charts and how many are in restricted ones. A feature count is
  chart metadata, which is public: `GET /v1/chart?name=` already reports each chart's.
- **A tile request without a signature or a valid token is not rejected.** It is served the
  public tile. Anonymous browsing must keep working on the tile route.
- **Offline export has no request to authorize.** Each region definition carries a boolean saying
  whether it includes restricted charts. A region that does is a licensed region: it holds
  restricted charts whatever their producer, and every tile blob in its archive is encrypted
  with a key unique to that archive. A region that does not holds no restricted chart and keeps
  today's format. Every purchaser downloads the same ciphertext.
- **The secret is symmetric.** HS256 with a secret shared between njord and the external server.
  Njord must never expose a route that mints or returns a token.

## Interface with the key issuer

Njord's contract is with one external server, the key issuer: the server that sells access,
validates purchases and gives purchasers their keys. In MX Mariner's
`docs/explorations_unimplemented/restricted_charts.md` that is its backend. Njord knows nothing
about users or purchases. It is configured with what each licensed region is sold as, reports
that in the manifest, and never acts on it ([The manifest: `product`](#the-manifest-product)).

**What crosses the boundary.**

| What | How | Used for |
| --- | --- | --- |
| The region manifest | `GET /v1/regions`, public | Each region, whether it is licensed (`restricted`), what it is sold as (`product`), and its newest archive: the file name, size, SHA-256, creation time and `producerCodes` |
| A region archive | `GET /v1/regions/{archive}`, with an admin signature from `GET /v1/admin` | The issuer relays the archive to purchasers byte for byte |
| `regionKeyMaster` | A secret both hold | Each derives an archive's key from its file name, so no key ever crosses the boundary ([Keys](#keys)) |
| `chartAccessJwtSecrets` | Secrets both hold | The issuer mints online tokens with one, and njord verifies a token against each |

Njord has no route that returns a key, mints, refreshes or inspects a token, or records a sale.

**Region names are the common unit.** `regionExports[].name` is the name in the manifest, in
archive file names and in a token. Njord maps region names to coverage, producers and products.
Producer codes cross the boundary only in the manifest's `producerCodes`, which the issuer uses
to calculate licensing usage.

**The manifest says which regions are licensed, and what each is sold as.** Each entry carries
`restricted`, the region's `regionExports[].restricted`, and `product`, the region's
`regionExports[].product`. The issuer keeps no mapping of its own: for a licensed region's
archive it requires a purchase of one of the product ids the manifest lists for that region.
One place holds the mapping, so the two servers cannot disagree about which regions are
licensed. A licensed region with no `product` is one nobody can buy: the issuer gives no key
for it, and a client does not offer it.

**Replacing a secret.**

- **`chartAccessJwtSecrets` is a list**, and a token is valid when it verifies against any
  entry. To replace a secret: add the new one to njord's list, have the issuer mint with it, and
  remove the old one from njord's list. A token minted with the old secret stops working when
  that secret is removed, and its holder sees public tiles until the client next asks the issuer
  for a token (at its next start or sign-in). Removing the old secret after the latest `exp` the
  issuer minted with it disturbs nobody. After a leak it is removed at once.
- **`regionKeyMaster` is not rotated.** Every archive key is derived from it, by njord and by the
  issuer, so there is no moment at which one side can change it alone. After a leak, njord and
  the issuer are given a new master together, and every licensed region is re-exported
  (`POST /v1/regions?name=`), which seals its new archive under the new master. The issuer keeps
  the old master only until each licensed region's listed archive is one exported after the
  change. The archives already downloaded stay readable by anyone who holds the old master;
  nothing njord does can change that. The `v1` in the key derivation's `info` string
  ([Keys](#keys)) is where a master generation would go if rotation is ever built.

**One purchase, two deliveries.** MX Mariner sells one subscription per licensed region. The
purchase earns the region's archive key, for offline use, and a place for the region in the
user's online token. The two end at different times. The token's entry ends when the
subscription expires. The installed archive stays usable for a grace period after that, until
the app uninstalls it (`restricted_charts.md` §9 and §13). Nothing in the offline design
depends on the token.

### The online token

The issuer mints HS256 JWTs with one of `chartAccessJwtSecrets`, and njord verifies them
locally. It mints one when it has verified a user's subscriptions: after a purchase, and when
the user's client starts or signs in.

**The payload**, for a user who holds two licensed regions bought at different times:

```json
{
  "sub": "user_8f3a1c",
  "iss": "https://accounts.example.com",
  "iat": 1753100000,
  "exp": 1785542400,
  "regions": [
    { "name": "REGION_A", "exp": 1785542400 },
    { "name": "REGION_B", "exp": 1769904000 }
  ]
}
```

- `regions[].name` is a configured region's name.
- `regions[].exp` is when the user's access to that region ends, in seconds since the epoch like
  the JWT's own `exp`. For MX Mariner it is the subscription's expiry, with no grace period.
- The token's `exp` is the latest of its regions' `exp`. After it the token grants nothing, so
  njord need not read it further.
- A name njord does not know, and the name of a region that is not licensed, add nothing.
- The compact form is `base64url(header).base64url(payload).base64url(HMAC-SHA256(...))`, with
  the header `{"alg":"HS256","typ":"JWT"}`.

**The request.** The client sends the token in a header, never as a query parameter, so it stays
out of logs and cache keys:

```
GET /v1/tile/10/164/356 HTTP/1.1
Host: njord.mxmariner.com
Authorization: Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOi...<signature>
```

- When the tile intersects the coverage of a licensed region the token names, and that region's
  `exp` has not passed, the restricted charts in the tile are drawn with their features.
- Otherwise each restricted chart contributes its `PLY` outline alone, as it does for an
  anonymous request.
- A missing or tampered token, and one whose regions have all expired, behave exactly as no
  token.

**What a region's tiles hold online is what its archive holds.** An archive tile of a licensed
region draws every restricted chart within the tile's bounds
([What a tile and the catalog hold](#what-a-tile-and-the-catalog-hold)), and so does the online
tile. At low zoom a tile is wide, so a region's token shows restricted charts well beyond its
coverage polygon there, exactly as the region's archive does.

**A token cannot be revoked.** Njord verifies it with no call to the issuer, so it is honored
until each region's `exp`. Online tiles are always the current data, so a region's `exp` must
not be later than the user's right to chart updates: the issuer sets it to the subscription's
expiry, and a lapsed subscription then has no online access to end early. A refunded purchase
does keep its online access until that expiry. An issuer that cannot accept that mints
shorter-lived tokens and refreshes them, at the cost of the user needing a network to the issuer
more often.

## Implementation

### 1. Configuration

`ChartsConfig` and `RegionExportConfig` are in `crates/njord-server/src/config.rs`. Every new key
has a default, so an existing `application.json` keeps loading. It does not keep its effect:
without `unRestrictedProducers` it restricts every chart.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `unRestrictedProducers` | array of integers | `[]` | The IHO producer codes (`DSID_AGEN`) whose charts are unrestricted. A chart whose producer is not listed is restricted. The configurations njord ships set it to `[550]`, NOAA |
| `regionExports[].restricted` | boolean | `false` | Whether the region includes restricted charts, which makes it a licensed region |
| `regionKeyMaster` | string, base64 of 32 bytes | absent | The master secret region archive keys are derived from ([Offline region archives](#offline-region-archives)) |
| `chartAccessJwtSecrets` | array of strings | `[]` | The HS256 secrets shared with the key issuer, for online tokens. A token is valid when it verifies against any of them; more than one only while a secret is being replaced |
| `chartAccessJwtIssuer` | string | absent | The expected `iss` claim; not checked when absent |

- `regionKeyMaster` and `chartAccessJwtSecrets` are delivered like `adminKey`, through the secret
  `cargo xtask secrets` writes. Neither may appear in the `application.json` that is checked in.
  `cargo xtask secrets` writes a fixed set of keys today (`crates/xtask/src/main.rs` reads
  `ADMIN_KEY` and its siblings and masks them in a dry run), so each of the two is added there,
  optional and masked the same way, in the stage that introduces it.
- `ChartsConfig` derives `Debug`. Both need a field type whose `Debug` does not print the value.
- `njord-ingest` runs the export worker with the same configuration, so `regionKeyMaster` must
  reach whichever process exports. From stage 2, a process that runs the export worker fails to
  start when a region is flagged `restricted` and `regionKeyMaster` is absent or not 32 bytes
  ([Keys](#keys)).
- With `chartAccessJwtSecrets` empty, no token is ever valid, and only a request with an admin
  signature may see a restricted chart. That is stage 1.
- `regionKeyMaster` and (in stage 3) `chartAccessJwtSecrets` are held in `config::Secret`, whose
  `Debug` prints `<redacted>`. `ChartsConfig::region_key_master` decodes the master, and an
  unusable one (absent, not base64, not 32 bytes) is no master.
- `WORLD` is the base map alone and is always public, whatever its `restricted` says
  (`RegionExportConfig::is_licensed`).
- **With `unRestrictedProducers` absent or empty, every chart is restricted.** The default fails
  closed. The three configurations njord ships get `"unRestrictedProducers": [550]` in stage 1:
  `crates/njord-server/resources/config/application.json`, `deploy/k8s/application.json` and the
  ConfigMap in `deploy/k8s/chart_server.yaml`. A deployment with an `application.json` of its own
  must add the key, or its NOAA charts are served to the admin alone.
- **Adding a code to `unRestrictedProducers` publishes every chart of that producer**, already
  ingested or not, at the next start ([Reconciling at startup](#reconciling-at-startup)). It is
  the one configuration change that exposes data. Removing a code withdraws that producer's
  charts the same way.
- A restricted producer needs no configuration. Its cells are restricted when they are ingested
  ([The first restricted cell](#the-first-restricted-cell)).

### 2. Schema: `charts.restricted`

`crates/njord-db/src/migrations.rs`:

- Migration 5, and the same column in `INITIAL_SCHEMA`, since a fresh database and a migrated one
  must end with the same schema (`crates/njord-db/tests/migrations.rs`):

  ```sql
  ALTER TABLE charts ADD COLUMN IF NOT EXISTS restricted BOOLEAN NOT NULL DEFAULT true;
  ```

- The default is `true`: a row is restricted until something says otherwise. Only a row written
  around `Db` (a test's raw `INSERT`) ever gets it.
- Migration 5 has an action, as migrations 2 and 3 have (`Action` in `migrations.rs`). It sets
  the column for every chart already there from `unRestrictedProducers`, with the statement of
  [Reconciling at startup](#reconciling-at-startup). The charts there today then go from having
  no column to `restricted = false` inside the migration. Done by the reconcile instead, that
  change would look like a changed list, and it would clear the tile cache and re-export every
  region for nothing.
- Migration 6 completes `chart_layer_counts`
  ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)).
- `CURRENT_VERSION` becomes 6.

**Writing the column.** Restriction is not ingested. It is derived from the row's own
`dsid_props` and the configured list, in the one statement that writes a chart row (the
`INSERT INTO charts` in `crates/njord-db/src/charts.rs`, which both ingest and `POST /v1/chart`
go through):

```sql
restricted = NOT COALESCE((dsid_props->>'DSID_AGEN')::int = ANY($n), false)
```

`$n` is `unRestrictedProducers`. A chart with no `DSID_AGEN` is restricted, and with an empty
list every chart is. `Db` is given the list when it is built, so no call site passes it and no
writer can forget it. A `Db` built without one (`Db::new`) has the empty list. `ChartInsert` does
not change.

**A `DSID_AGEN` that is not an integer is an error.** The cast to `int`
fails for a string such as `"NOAA"` and for a number such as `550.5`, and the statement fails
with it:

- The insert fails and the chart is not written, as for any failed insert. Ingest writes
  `DSID_AGEN` as a JSON integer, so only a hand-made `POST /v1/chart` body can do this.
- A row like that can then exist only if it was written before stage 1. None is expected: every
  chart in staging and production was ingested from a NOAA cell. Migration 5's action and the
  startup reconcile each read every row, so they would find one, and the process would not start
  ([Reconciling at startup](#reconciling-at-startup)).
- So `Db::find_chart_info`, which reads `DSID_AGEN` for every tile from stage 2 on, never meets
  one.

#### Reconciling at startup

After `migrate`, each process sets the column for every chart from the configured list:

```sql
UPDATE charts
SET restricted = NOT COALESCE((dsid_props->>'DSID_AGEN')::int = ANY($1), false)
WHERE restricted IS DISTINCT FROM NOT COALESCE((dsid_props->>'DSID_AGEN')::int = ANY($1), false);
```

When it changes a row, the configured list differs from the one the stored data was made with,
and everything derived from the old list is stale. That holds in both directions: with a code
removed, cached tiles and public archives still hold that producer's charts, and with a code
added they lack them.

- clear the tile cache (`TileCache::clear`);
- clear the export state of every region except `WORLD` (`Db::clear_region_export_state`) and
  wake the export worker.

The statement is idempotent, so replicas starting together are harmless. It is a safety net, not
a procedure: between the restart and the end of the re-export, the manifest still lists an
archive made under the old list.

**In the planned rollout it never changes a row.** Migration 5 classifies the charts already
there, `unRestrictedProducers` stays `[550]`, and a restricted producer's cells need no change
to the list. The reconcile changes a row only when the list itself is changed while charts of
the producer added or removed are in the database.

**A failed reconcile is fatal.** `njord-server` and `njord-ingest` run it right after `migrate`
and treat its error as they treat a failed migration: the process logs it and exits before it
serves a request or starts a worker. A process that cannot establish which charts are restricted
must not serve any. The causes are a database failure and a chart whose `DSID_AGEN` is not an
integer ([Schema](#2-schema-chartsrestricted)); the fix for the second is to correct or delete
that chart's row.

#### Feature counts per chart and layer

`GET /v1/feature/layer/{layer}` reports how many of a layer's features are in unrestricted charts
and how many in restricted ones, on every page, and pages past the features a request may not see
([Routes that return feature data](#5-routes-that-return-feature-data)). Neither can be done from
`features` alone in reasonable time, so a table holds, for each chart and layer, how many
features the chart has there and the range of their ids:

```sql
CREATE TABLE IF NOT EXISTS chart_layer_counts
(
    chart_name VARCHAR NOT NULL REFERENCES charts (name) ON DELETE CASCADE,
    layer      VARCHAR NOT NULL,
    features   BIGINT  NOT NULL,
    min_id     BIGINT  NOT NULL,
    max_id     BIGINT  NOT NULL,
    PRIMARY KEY (layer, chart_name)
);
CREATE INDEX IF NOT EXISTS chart_layer_counts_chart_idx ON chart_layer_counts (chart_name);
```

The primary key serves the lookup by layer, and the index serves the rewrite and the cascade by
chart. Migration 5 creates the table, and migration 6 adds `min_id` and `max_id` and fills it.
`INITIAL_SCHEMA` has the finished table. The two columns came second because the problem they
solve showed only against real restricted charts, after a database had already run migration 5.

**Why the counts.** Measured on 2026-11-24 on a development database larger than production's
(9,448 charts, 9.76 million features, an 11 GB `features` heap):

| Query | Time |
| --- | --- |
| Today's page query, 5 features of `SOUNDG` | 20 ms |
| The two totals counted from `features` joined to `charts`, `SOUNDG` (4.47 million features) | 5.4 to 5.9 s |
| The same, `DEPCNT` (0.91 million) | 5.8 to 5.9 s |
| The same, `BOYLAT` (40 thousand) | 0.2 to 0.6 s |
| The two totals from `chart_layer_counts` joined to `charts`, `SOUNDG` | 10 to 20 ms |
| Building `chart_layer_counts` (283,586 rows, 16 MB) | 7.6 s |

To count a large layer split by chart, PostgreSQL reads the whole `features` table, so the count
costs the same on the first page as on any other. Serving the totals on the first page only
would not have helped.

**Why the id ranges.** A page is the next 5 features by id that the request may see. Read
straight off `features_layer_id_idx` with a filter on `charts.restricted`, an anonymous page
must walk every restricted feature that lies before its next public one. On that same database,
which holds 2,168 restricted charts, every one of `SOUNDG`'s 1.25 million restricted features
has a lower id than any of its 3.2 million public ones, because the restricted cells were
ingested first:

| First anonymous page of `SOUNDG` | Time |
| --- | --- |
| The index scan with the filter, as first built | 2.3 to 4.6 s |
| The per-chart rows of `chart_layer_counts` for the layer (totals and ranges in one query) | 20 ms |
| One scan of the layer bounded to a window of ids | 11 ms |

A chart's features in a layer lie between its `min_id` and `max_id`. The union of those ranges
over the charts a request may see is a set of id windows, and nothing the request may see lies
outside them. `Db::find_layer_positions_page` reads the layer one window at a time, in id order,
until the page is full, so the features of other charts between two windows are never read. In
that database no restricted chart's range overlaps a public window at all. Where ranges do
overlap, the scan inside a window still filters on `charts.restricted`.

**Filling it.** Migration 6 fills the table once, in the migration's own statement:

```sql
INSERT INTO chart_layer_counts (chart_name, layer, features, min_id, max_id)
SELECT chart_name, layer, count(*), min(id), max(id) FROM features GROUP BY chart_name, layer;
```

**Keeping it current.** A chart's rows are rewritten whenever that chart's features are written,
on the same connection and, where there is one, in the same transaction:

```sql
DELETE FROM chart_layer_counts WHERE chart_name = $1;
INSERT INTO chart_layer_counts (chart_name, layer, features, min_id, max_id)
SELECT chart_name, layer, count(*), min(id), max(id) FROM features
WHERE chart_name = $1 GROUP BY chart_name, layer;
```

That is one `pub(crate)` function in `crates/njord-db`, called from the three places that insert
features:

- `FeatureInstall::commit` (`crates/njord-db/src/features.rs`), before the transaction commits.
  This is ingest.
- `Db::geojson_insert` (`crates/njord-db/src/geojson.rs`), after its inserts. This is
  `POST /v1/geojson`.
- `Db::insert_feature`, which only tests call.

Counting once per chart, not once per feature, keeps ingest's cost to one grouped read of the
chart's own rows through `features_chart_zoom_idx`.

Features are removed only with their chart. `ON DELETE CASCADE` removes the chart's rows with
the chart row (the chart delete and the replace in `Db::insert_chart_tracked`), and
`Db::truncate_all` truncates `charts` with `CASCADE`, which empties this table too.

**The table guards nothing.** Which features a request receives is decided by
`charts.restricted` in the feature queries, never by this table. A row that is out of date can
misreport a total, or leave a feature off a page whose windows no longer cover it. It cannot
expose a feature.

**Rebuilding it.** A process older than stage 1 writes features without rewriting these rows.
That happens only when an older image runs against a migrated database: during the rolling
deploy of the release while an ingest is in flight, or after a rollback. Deploy the release with
no ingest running. If an older image did ingest, run this once with the new image deployed:

```sql
TRUNCATE chart_layer_counts;
INSERT INTO chart_layer_counts (chart_name, layer, features, min_id, max_id)
SELECT chart_name, layer, count(*), min(id), max(id) FROM features GROUP BY chart_name, layer;
```

### 3. Models

`crates/njord-model/src/chart.rs` and `region.rs` (the contract with the web UI and other
clients), and `crates/njord-db/src/charts.rs`:

- `njord_db::ChartInfo` gains `restricted: bool`, selected by `Db::find_chart_info`, so the tile
  encoder filters without a second query. In stage 2 it also gains `producer: Option<i32>` (the
  chart's `DSID_AGEN`), which the export reports in the manifest
  ([The manifest](#the-manifest-restricted-and-producercodes)).
- `njord_model::Chart` gains `restricted: bool` (`CHART_COLUMNS` and `chart_from_row`), so
  `GET /v1/chart?name=` tells a client the chart needs a license. Its producer is already there,
  in `dsid_props`.
- `njord_model::LayerQueryResultPage` gains `total_unrestricted: i64` and `total_restricted: i64`
  (`totalUnrestricted` and `totalRestricted` on the wire): the number of the layer's features in
  unrestricted charts and in restricted charts
  ([Routes that return feature data](#5-routes-that-return-feature-data)).
- `njord_model::RegionManifestEntry` gains `restricted: bool`, the region's configured flag, and
  `producer_codes` ([Offline region archives](#offline-region-archives)). Both arrive in stage 2.

`njord-model` must still build for `wasm32-unknown-unknown`.

### 4. The tile encoder

`crates/njord-server/src/tile_encoder.rs`. One value, `include_restricted`, is threaded from the
three entry points into `chart_inputs` and `add_charts`. It says whether the restricted charts
in the tile may be drawn.

It is one boolean for the tile and not a set of producers. The restricted charts are every chart
whose producer is not in `unRestrictedProducers`, which no list names, and a request that may see
one restricted chart in a tile may see them all ([Decisions](#decisions)).

| Entry point | `include_restricted` |
| --- | --- |
| `tile` | Whether the request may see restricted charts in this tile ([Request access](#6-request-access)): true for the admin and, in stage 3, for a token with a region the tile lies in; otherwise false |
| `info` | The same value as `tile` for that request |
| `archive_tile` | True for a licensed region and false for a public one. In stage 1 every region is public, so it is always false |

- `eligible` becomes `0 ≤ chart.zoom ≤ z` **and** the chart is public or `include_restricted` is
  true. It is called in both `chart_inputs` (which features are fetched) and
  `add_charts` (which charts are drawn), and the two must agree.
- In `add_charts`, drawing a chart and subtracting its coverage from the area still to fill sit
  under the same `eligible` test. That is required: a restricted chart that is not drawn must not
  claim its area, or the tile would have a hole where smaller-scale public charts and the base
  map should show.
- The `PLY` boundary is still added for every intersecting chart. Its properties change from
  empty to `{"restricted": <chart.restricted>}`. The value is the chart's flag, not the
  requester's access.
- `archive_tile` keeps its emptiness test (`has_features(&["PLY"])`): a tile whose only content
  is outlines is still left out of an archive.

### 5. Routes that return feature data

Every route that returns S-57 feature data must refuse restricted charts to a request that may
not see them. This is the complete list, from the router in `crates/njord-server/src/lib.rs`:

| Route | Handler | Returns | Change |
| --- | --- | --- | --- |
| `GET /v1/tile/{z}/{x}/{y}` | `handlers/tile.rs` | The vector tile | `include_restricted` from the request ([The tile encoder](#4-the-tile-encoder)) |
| `GET /v1/tile/{z}/{x}/{y}?info=true` | `handlers/tile.rs` | The tile's chart features as GeoJSON | The same value as the tile |
| `GET /v1/geojson?chart_name=&layer_name=` | `handlers/geojson.rs`, `Db::geojson_layer` | Every feature of one layer of one chart | Signed: the handler takes `Signed` |
| `GET /v1/feature/layer/{layer}` | `handlers/feature.rs`, `Db::find_layer_positions_page` | Position and full props of a layer's features, across all charts | Restricted charts' features are left out unless the request has an admin signature; the page gains the layer's two totals |
| `GET /v1/feature/lnam/{lnam}` | `handlers/feature.rs`, `Db::find_feature` | Geometry and props of one feature | A restricted chart's feature is not found unless the request has an admin signature |

**`/v1/geojson` becomes an admin route.** It takes the `Signed` extractor, as `POST /v1/geojson`
and the change reports already do:

- A request without a valid admin signature gets an empty 401, for a public chart as for a
  restricted one. The signature check runs before anything else, so it also comes before the
  route's existing 404.
- A signed request gets what the route returns today, restricted charts included.
  `Db::geojson_layer` needs no restriction filter.
- A token never opens it.
- Its `#[utoipa::path]` gains `security(("admin_signature" = []))` and the 401 response.
- The web UI does not call it.

**`/v1/feature` stays public and leaves the restricted charts out.** The handler takes
`ChartAccess` ([Request access](#6-request-access)) and passes `is_admin()` to both queries as
`include_restricted`:

- Without a valid admin signature, both queries add `AND NOT charts.restricted`. With one, they
  run as they do today.
- A missing, malformed or expired signature is not a 401. The route is public, so the request is
  answered as an anonymous one, as on the tile route.
- A token never opens the restricted charts here: `is_admin()` is false for
  `ChartAccess::Regions`. Only the tile route reads a token's regions.
- A response made for the admin carries `Cache-Control: private`, as a tile made for the admin
  does.
- The `#[utoipa::path]` gains the optional `signature` parameter
  (`security((), ("admin_signature" = []))`) and the two new fields. It gains no 401.

`layer/{layer}` (`Db::find_layer_positions_page(layer, start_id, include_restricted)`):

- The page is the next 5 features after `start_id` that the request may see. `last_id` is still
  the largest id served, so paging passes over the restricted charts' rows with no change to the
  client. It passes over them without reading them, by the id ranges in `chart_layer_counts`
  ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)): a page costs the
  same however many restricted features lie before its next public one.
- The page gains the layer's two totals:

  ```json
  { "lastId": 48213, "items": [ … ], "totalUnrestricted": 812, "totalRestricted": 96 }
  ```

- `totalUnrestricted` is the number of the layer's features in unrestricted charts, and
  `totalRestricted` the number in restricted charts. Both count the whole layer, not what is left
  after `start_id`, so they are the same on every page.
- Both are the same for every request, signed or not. `totalRestricted` is how an anonymous
  client learns that features were left out. A signed request pages through
  `totalUnrestricted + totalRestricted` features, an anonymous one through `totalUnrestricted`.
- They come from one query beside the page query, over `chart_layer_counts`
  ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)), which holds at
  most one row per chart for the layer:

  ```sql
  SELECT coalesce(sum(c.features) FILTER (WHERE NOT charts.restricted), 0)::bigint,
         coalesce(sum(c.features) FILTER (WHERE charts.restricted), 0)::bigint
  FROM chart_layer_counts c JOIN charts ON c.chart_name = charts.name
  WHERE c.layer = $1;
  ```

- An unknown layer is still an empty page, with both totals 0.
- The totals are on every page, and both fields are always present on the wire. They are never
  counted from `features`: that takes over 5 seconds for a large layer.
- A TOPMAR's `_PTFM` and `_ASOC` are still computed from every chart's features
  (`associated_layer_names`). They name layers, never a feature.

`lnam/{lnam}` (`Db::find_feature(lnam, include_restricted)`):

- The query joins `charts`. When several charts carry the `LNAM`, the lowest id among the charts
  the request may see wins.
- An `LNAM` that only restricted charts carry is, to an unsigned request, the same empty 404 as
  an unknown one.
- `FeatureRecord` does not change. The totals are the layer page's alone.

The web UI's layer browser (`crates/njord-web/src/ui/layer.rs`, through
`api::features_by_layer`) is the web UI's one caller, and it keeps working without a sign-in.
When a signature is stored it sends it, as `api::change_report_page` does, so the admin's list
includes the restricted charts. It shows both totals, and when `totalRestricted` is not 0 and
there is no signature, it says that many features are in restricted charts and need a sign-in.

**Routes that need no change**, and why:

| Route | Why |
| --- | --- |
| `GET /v1/chart?name=` | Chart metadata, treated as public: coverage, scale, dates, `dsid_props`, `chart_txt`, layer names and the feature count. Gains `restricted` |
| `GET /v1/chart_catalog`, `GET /v1/chart_editions` | Chart names and edition keys |
| `GET /v1/regions` | The manifest; no chart data |
| `GET /v1/regions/{archive}` | Signed. A licensed region's archive is encrypted |
| `GET /v1/change_reports`, `GET /v1/change_reports/{date}` | Signed. Chart names and feature counts |
| `POST`/`DELETE /v1/chart`, `POST /v1/geojson`, `/v1/enc_save`, `/v1/enc_url`, `/v1/nuke`, `DELETE /v1/cache`, `/v1/ws/enc_process` | Signed writes and ingest status |
| `/v1/style`, `/v1/tile_json`, `/v1/icon`, `/v1/sector_svg`, `/v1/content`, `/v1/about`, `GET /v1/cache` | No chart data |

A new route that returns feature data is added to the first table, with its restriction check,
in the same change.

### 6. Request access

A new module, `crates/njord-server/src/chart_access.rs`, answers one question for the tile route:
may this request see the restricted charts in this tile? For `/v1/feature` it answers a
narrower one: is this request the admin's?

```rust
/// What a request may see of the restricted charts.
pub enum ChartAccess {
    /// A valid admin signature: everything.
    Admin,
    /// The licensed regions a valid token names whose `exp` has not passed; empty for an
    /// anonymous request.
    Regions(Vec<String>),
}

impl ChartAccess {
    /// Whether the request may see the restricted charts in tile `t`.
    pub fn sees_restricted_in(&self, state: &AppState, t: TileXyz) -> bool;

    /// Whether the request carries a valid admin signature.
    pub fn is_admin(&self) -> bool;
}
```

The tile route's `#[utoipa::path]` documents both: the optional `signature` parameter in stage 1
(`security((), ("admin_signature" = []))`), and in stage 3 an optional bearer token, as a second
security scheme in `crates/njord-server/src/openapi.rs`. It gains no 401.

`ChartAccess` is an extractor like `Signed`, except that it cannot fail: its `FromRequestParts`
has `Rejection = Infallible`. `handlers/tile.rs` takes it and passes `sees_restricted_in` for the
requested tile to `tile_encoder::tile` and `tile_encoder::info`. `handlers/feature.rs` takes it
and reads `is_admin()` alone
([Routes that return feature data](#5-routes-that-return-feature-data)). The access comes from
the first of two sources that applies.

**The admin signature (stage 1).**

- The `signature` query parameter is verified exactly as `Signed` verifies it
  (`Verifier::verify_query` against the external base URL).
- A valid signature is `ChartAccess::Admin`, and `sees_restricted_in` is true for every tile.
- A missing, malformed or expired signature is not a 401 here. The tile route is public, so the
  request falls through to the token, and then to no access. A map whose signature expires
  (`adminExpirationSeconds`) goes back to public tiles.

**The token (stage 3).**

- **Verification.** Read `Authorization: Bearer <jwt>`, split the compact form on `.`,
  base64url-decode the three parts, recompute HMAC-SHA256 over `header.payload` with each entry
  of `chartAccessJwtSecrets` in turn, and compare with `subtle::ConstantTimeEq`. The token is
  valid when one matches. `signature::hmac` is the primitive and `signature::Verifier::verify`
  is the model for the comparison. The header's `alg` must be `HS256`. `exp` must be in the
  future, and `iss` must equal `chartAccessJwtIssuer` when that is configured.
- **Claims.** `regions`, an array of `{ "name", "exp" }`. `sub` is informational.
- **Which regions are kept.** An entry is kept when its own `exp` is in the future and its
  `name` is a `regionExports` entry whose `restricted` is true. Every other entry is dropped:
  an unknown name, a public region, an expired entry.
- **From regions to tiles.** `sees_restricted_in` is true when the tile intersects the coverage
  of a kept region, and false otherwise. The tile is
  its unexpanded envelope (`TILE_SYSTEM.create_tile_clip_polygon(x, y, z, 0)`), the same one
  `chart_inputs` tests chart coverage against. A shared boundary counts as intersecting.
- **Region coverage is parsed once.** The licensed regions' polygons are parsed from their WKT
  at startup and kept in `AppState`, so the test is an in-memory intersection with no query. A
  licensed region whose coverage does not parse fails startup, since its tokens would silently
  grant nothing.
- A missing header, a malformed or expired token, a bad signature and an unconfigured secret all
  yield no regions. Malformed input must never be a 500.
- **CORS does not change.** `cors.rs` keeps refusing a preflight that asks for `Authorization`,
  so a browser on another origin cannot send a token to njord directly. That is deliberate. A
  request with `Authorization` is never a simple request, and a browser caches a preflight per
  URL, so allowing it would cost one `OPTIONS` round trip for every distinct tile. A browser
  client on another origin instead reaches njord through a reverse proxy on its own origin
  ([Clients](#9-clients)), where no preflight is sent.

**Response headers.** A tile response has no `Cache-Control` and no `Vary` today. Both rules
cover every response of the tile route, the `info=true` JSON as well as the tile.

- **Stage 1.** A response made with `include_restricted` true carries `Cache-Control: private`,
  so a cache between njord and the client never stores it. The admin's signature is part of the
  URL, so no cache can confuse the admin's tile with the public one.
- **Stage 3.** Every tile response carries `Vary: Authorization`, whatever the request may see.
  A token is a header, so the public tile and a token holder's tile have the same URL. Without
  `Vary` on the public response, a cache that holds it may serve it to a request that carries a
  token, and a purchaser sees public tiles. A browser client's proxy is such a cache if it
  caches at all.

### 7. The tile cache

`crates/njord-server/src/tile_cache.rs`. Once a tile's content depends on what the request may
see, the cache key must carry that, or one request's tile is served to another. This is a
correctness and security requirement.

- `get` and `put` take the request's `include_restricted` beside `z`, `x`, `y`.
- With it false, the tile is the public one and stays where it is,
  `<chartTempData>/tiles/{z}/{x}/{y}.mvt`. That layout is the one the Debian package and the
  operations documents describe.
- With it true, the tile is stored at `<chartTempData>/tiles/restricted/{z}/{x}/{y}.mvt`.
- A tile so has two variants. The admin and every token holder with a region there share the
  second.
- `clear` removes the whole base directory, so it covers both. `counts` skips a directory whose
  name is not an integer, so `GET /v1/cache` keeps reporting the public tiles alone.
- The key is what the request may see, not the token: that is resolved to one boolean per
  requested tile before the cache is read ([Request access](#6-request-access)).
- **The region export never reads or writes the tile cache**, and that must stay true. A licensed
  region's render includes restricted charts for every tile, with no request behind it.

This is part of stage 1: the admin's tiles hold restricted charts as soon as one is ingested.

### 8. The coverage outline's color

`crates/njord-symbology/src/layers/ply.rs` draws every chart's outline in `CURSR`. A restricted
chart's outline is drawn in `CHRED` (already in `njord_model::Color`), picked by the new feature
property with a `case` expression, the pattern `text_color` in `layers/soundg.rs` uses:

```rust
line_color: Some(json!([
    "case",
    ["==", ["get", "restricted"], true],
    b.color(Color::CHRED),
    b.color(Color::CURSR),
])),
```

The color follows the chart's flag, never the viewer's access. The style goldens for the `PLY`
layer change with it.

The layer keeps its zoom range, 0 to 9. A chart's outline is an overview aid, for a restricted
chart as for any other. At zoom 10 and above no outline is drawn, so nothing on the map marks a
restricted chart there: an unlicensed viewer sees the smaller-scale public chart or the base
map. `GET /v1/chart?name=` and the manifest are how a client learns a chart or a region needs a
license.

### 9. Clients

- **Njord's web UI** (`crates/njord-web`) has one kind of sign-in, the admin's, and sends no
  token. To an anonymous visitor it shows a restricted chart as an outline in `CHRED` below
  zoom 10, where every chart's outline is drawn, and its chart page can show `restricted` from
  `GET /v1/chart?name=`. Its layer browser lists the features of the unrestricted charts and
  says how many more are in restricted charts.
- **The web UI signed in as admin** holds an admin signature. Its layer browser sends it, and
  then lists the restricted charts' features too
  ([Routes that return feature data](#5-routes-that-return-feature-data)). To show the admin
  the restricted charts on the map, it adds the `signature` query parameter to tile requests
  with maplibre-gl-js's `transformRequest` map option; `Controller` in
  `crates/njord-web/src/controller.rs` builds the options object where it goes.
- **A client that holds a token** attaches it to tile requests as an `Authorization` header:
  through the HTTP hooks of the MapLibre native SDKs, and in a browser through the same
  `transformRequest` option.
- **A browser client on another origin goes through a proxy on its own origin.** Njord allows no
  cross-origin `Authorization` ([Request access](#6-request-access)), so the client's own site
  forwards its style, TileJSON and tile requests to njord. The proxy is part of that client's
  deployment, not of njord. It must:
  - forward the `Authorization` header;
  - pass the forwarded host and scheme, so the style and the TileJSON njord builds name the
    proxy's origin (`Origin::of` in `crates/njord-server/src/forwarded.rs` reads them);
  - not cache a tile across users: honor `Cache-Control: private` and `Vary: Authorization`.

  MX Mariner's web app (`mxmariner.com/app`) reads `njord.mxmariner.com` directly today and
  needs such a proxy before it can show a licensed chart online. Its native apps do not.
- **MX Mariner's apps** read licensed charts from encrypted region archives when offline, and
  send the token when they load njord's online style and tiles (`restricted_charts.md` §13).

## Offline region archives

This is njord's part of MX Mariner's `docs/explorations_unimplemented/restricted_charts.md`. The key
endpoint, purchase validation, device key storage and expiry belong to the key issuer and are
described there. The code is `crates/njord-server/src/regions/export.rs` unless another file is
named.

### Which charts and which regions

- **Restricted chart.** A chart whose `charts.restricted` is true
  ([Schema](#2-schema-chartsrestricted)).
- **Licensed region.** A `regionExports` entry whose `restricted` is true. It includes the
  restricted charts, whatever their producer, and every tile blob in its archive is encrypted.
- **Public region.** An entry whose `restricted` is false. It is exported exactly as today and
  holds no restricted chart.
- `WORLD` is the base map alone and is always public.

**Today's regions stay public, and a licensed region is a new one.** The deployed regions
(`WORLD` and `REGION_01` to `REGION_09`, in `deploy/k8s/chart_server.yaml`) are all public and
are not changed. A licensed region is a new `regionExports` entry with its own name and
coverage.

A licensed region belongs to one environment, so it is not written in `chart_server.yaml`: it
is an entry of that environment's `licensed_regions` in `crates/xtask/src/main.rs`, which
`cargo xtask` renders after the public regions. Staging has one, `REGION_XX`: a polygon over
each group of the restricted test cells it holds, none of which a public region's chart
overlaps. Production has none.

- **It may overlap a public region.** Each archive is exported on its own. Where the two
  overlap, the licensed region's tiles hold the public charts too, and the public region's hold
  no restricted chart. Which tile a client shows when it has both installed is the client's rule
  (`restricted_charts.md` §10).
- **It is listed as soon as it is configured**, with `null` archive fields until its first
  export.
- **Its first export does not wait for a restricted cell.** A region is exported when any chart
  intersects it, so a licensed region drawn over waters the NOAA charts cover is exported, and
  encrypted, with public charts alone. Ingesting the first restricted cell in it re-exports it.
  The issuer should not sell a region before that export.

### What a tile and the catalog hold

An archive tile is the live tile: `archive_tile` draws every chart within the tile's bounds, not
only the charts of the region.

| | Licensed region | Public region |
| --- | --- | --- |
| Tiles | Every chart within the tile's bounds, restricted ones included (`include_restricted` is true) | Every public chart within the tile's bounds; restricted charts are left out, and the public charts and base map beneath them show |
| `charts` catalog | Every chart whose coverage intersects the region | The public charts whose coverage intersects the region |
| `chart_tiles`, candidate tiles | Derived from that catalog's charts | Derived from that catalog's charts |

- `Db::find_charts_in_region` (`crates/njord-db/src/regions.rs`) takes the region's flag and adds
  `AND (NOT restricted OR $2)`. The catalog, the candidate tiles and the `chart_tiles` edges all
  follow from its result (`compile_tile_coordinates`), so they need no separate filter.
- `Db::region_needs_rebuild` takes the same flag and the same clause, so ingesting a restricted
  chart does not re-export a public region whose archive it cannot change.
  `Db::regions_containing_chart` likewise, for a deleted chart.
- A region's flag is not recorded with its export. After changing `regionExports[].restricted`,
  re-render the region with `POST /v1/regions?name=`. Forgetting to is safe in both directions:
  the old archive is either still encrypted or holds no restricted chart.

### An export that cannot succeed is refused at startup

A licensed region cannot be exported without a usable `regionKeyMaster`, and the export never
falls back to plain tiles ([Keys](#keys)). That refusal is made at startup, in the processes that
export, and not left to the export itself:

- The export worker retries a stale region at once: `export_next` takes the first stale region,
  and after a failed render `RegionWorker::run` loops with no wait. A region whose export always
  fails would spin the worker and keep every region configured after it from exporting.
- So `spawn_ingest_workers` checks first (`AppState::check_region_keys`), before it recovers or
  starts anything, when the export worker would run. `njord-ingest`, and `njord-server` with
  `enableIngestion`, exit with an error naming the region. A server that exports nothing is not
  checked and needs no master.
- `export_region` checks again and fails before it writes anything.
- This turns the plan's own always-failing export into a startup check. It does not fix the
  worker: any other export that fails every time, such as a region whose coverage PostGIS cannot
  parse, still spins it. A wait after a failed render, or moving on to the next stale region,
  would fix the general case, and is separate work.

Stage 1, built before archives could be sealed, refused every region flagged `restricted` at
startup and exported every region as public. Stage 2 replaced that with the check above.

### Region names and archive files

`Regions::archives_for_region` (`crates/njord-server/src/regions/mod.rs`) decides which files are
a region's archives, for the manifest and for pruning. Today it takes every file whose name
starts with the region's name and ends in `.mbtiles`, so a region `REGION_04` also claims the
archives of a region `REGION_04_X`: its manifest entry can name the other region's archive, and
its prune deletes them. The deployed names do not collide, but new regions are about to be
named, and a public region claiming a licensed region's archive is the worst case.

- Stage 2 changes the match to the exact form the export writes: `<region>_<stamp>.mbtiles`,
  where `<stamp>` parses as `yyyy-MM-ddTHH-mm-ss`. `Regions::archive_timestamp` returns `None`
  for a name that lacks the `<region>_` prefix, instead of parsing the whole name.
- Any region name is then safe beside any other. The plan sets no naming rule.
- A file with an unparsable stamp is no longer a region's archive: it is not listed and not
  pruned. Today it sorts last and is pruned as the oldest.
- `testdata/regions/timestamps.json` pins the old behavior on purpose ("the WA/WA_SOUND prefix
  overlap is pinned as is", "unparsable stems last"), as recorded from the Kotlin server. Those
  cases change with the code, as a decided divergence.

### Keys

- **Master secret.** `regionKeyMaster`, 32 random bytes, shared with the key issuer (MX Mariner's
  document calls it `REGION_KEY_MASTER`). It is not one of `chartAccessJwtSecrets`. Njord stores
  no per-archive key and has no route that returns one.
- **Archive key.** `HKDF-SHA256(ikm = master, salt = none, info = "mxmariner/tile-key/v1/" +
  archive file name)`, 32 bytes. The archive file name is the final name,
  `<region>_<yyyy-MM-ddTHH-mm-ss>.mbtiles`, not the `.tmp` name the export writes to. Names are
  timestamped and never reused, so every export gets a new key and the issuer derives the same
  key independently.
- **Key id.** The first 4 bytes of `SHA-256(archive file name)`. Public; it only selects a key.
- **A licensed region without a usable master fails startup.** With any region flagged
  `restricted` and `regionKeyMaster` absent or not 32 bytes, a process that runs the export
  worker does not start, and the error names the region. That is `njord-ingest`, and
  `njord-server` with `enableIngestion`, in both cases unless `enableRegionExport` is off. A
  process that runs no export worker needs no master and starts without one.
- The check is at startup because an export that fails every time spins the export worker and
  keeps the regions after it from exporting
  ([An export that cannot succeed is refused at startup](#an-export-that-cannot-succeed-is-refused-at-startup)).
- The export checks again and fails rather than write a plain tile. It never falls back to
  writing plain tiles.

### Blob format

Each tile is gzipped as today (`gzip`), then sealed with XChaCha20-Poly1305 (the RustCrypto
`chacha20poly1305` crate; the key derivation uses `hkdf`):

```
"MXT1" (4) | key id (4) | nonce (24, random) | ciphertext of the gzipped tile | tag (16)
```

- The 8-byte header (magic and key id) is the AEAD's associated data.
- The nonce comes from the operating system's random generator, fresh for every blob.
- The tile coordinate is deliberately not bound.
- The magic cannot be confused with gzip (`1f 8b`), so a reader decides per blob.
- Test vectors (master, archive file name, nonce, plaintext, key, key id, blob) are checked in
  as `testdata/regions/mxt1_vectors.json` and shared with MX Mariner's decryptor, which opens
  blobs for its map and for its depth reader. They were written with libsodium
  (`crypto_aead_xchacha20poly1305_ietf_encrypt`) and an HKDF spelled out by hand, not by njord,
  so njord's sealing (`crates/njord-server/src/regions/seal.rs`, on the RustCrypto
  `chacha20poly1305` and `hkdf` crates) is checked against them as the readers are.

### Archive metadata

`metadata_rows` writes the MBTiles `metadata` table. For a licensed region:

| Name | Value |
| --- | --- |
| `njord:schema_version` | `2`. A client that knows only version 1 refuses the archive instead of installing tiles it cannot read |
| `njord:encryption` | `MXT1`, the blob format |
| `njord:key_id` | The key id as 8 lowercase hexadecimal digits |

A public region's metadata does not change: `njord:schema_version` stays 1, and the two new rows
are absent. `CATALOG_SCHEMA_VERSION` is one constant today and becomes a value chosen per
archive. `testdata/regions/metadata.json`, `schema.sql` and `archive.json` keep pinning the public
layout.

### The manifest: `restricted` and `producerCodes`

`GET /v1/regions` reports whether each region is licensed and, for its newest archive, the IHO
producer codes within it:

```json
{ "name": "…", "restricted": false, "archive": "…", "archiveSha256": "…", "producerCodes": [550] }
```

- **`restricted`** is the region's `regionExports[].restricted`, read from the configuration on
  every call. It is present before the region's first export. It describes the configuration,
  not the listed archive: after the flag is changed and until the region is re-exported, the
  listed archive was made under the old value
  ([What a tile and the catalog hold](#what-a-tile-and-the-catalog-hold)). The archive's own
  `njord:encryption` metadata row is what says a given file is encrypted.

`producerCodes`:

- **What it holds.** The `DSID_AGEN` of every chart that contributed a feature to a tile of the
  archive, public producers included, sorted ascending, without duplicates. A restricted chart
  with no `DSID_AGEN` has no code to report and adds nothing to the list.
- **Why from the tiles.** A tile draws charts from beyond the region, so the region's catalog
  undercounts. `add_charts` knows which charts it drew a feature for, and `archive_tile` returns
  their producer codes beside the tile's bytes (today it returns the bytes alone). The export
  collects them over every tile it renders.
- **Where it is kept.** The manifest is rebuilt from the archive directory on every call, so the
  set is written beside the archive as `<archive>.producers` (a JSON array), as the checksum is
  written to `<archive>.sha256`. `Regions::prune_old_archives` deletes it with the archive.
- **When it is written.** Before the archive's `.tmp` file is renamed into place, under the final
  archive name. `Regions::manifest` lists an archive as soon as the renamed file exists, so the
  archive must never exist without its sidecar. A failed export removes the sidecar with the
  `.tmp` file.
- **Before the first export**, and for an archive with no sidecar, `producerCodes` is `null`, like
  the other archive fields.
- The seller calculates licensing usage from it.

### The manifest: `product`

Built on 2026-12-03, and in staging since that day.

A region is configured with the store products it is sold as, and `GET /v1/regions` reports
them:

```json
{
  "name": "REGION_XX",
  "restricted": true,
  "product": {
    "title": "Sample Region XX Download, Update & Use Pass",
    "description": "Subscription to the sample region xx allows you to download, update and use the region until the subscription expires.",
    "productIds": [
      { "key": "region_xx_yearly", "ttlGraceDays": 21 }
    ]
  }
}
```

- **`regionExports[].product`** is optional. The manifest reports it as configured, and `null`
  for a region without one. Like `restricted` it is read from the configuration on every call,
  so it is present before the region's first export and a change to it needs no re-export.
- **`title` and `description`** are what a client shows for the purchase.
- **`productIds`** lists the store products that open the region, each with its terms. A
  region can have more than one, for example a second subscription period.
- **`key`** is the store product id. It is the same string in every store the product is sold
  in.
- **`ttlGraceDays`** is how many days after a subscription period ends an installed copy of
  the region stays usable (`restricted_charts.md` §8).
- **The length of a period is not here.** The store that sells the product sets it, and the
  key issuer and the clients take it from the store.
- **Njord reports the product and never acts on it.** It validates no purchase, and nothing in
  the export, the archive, a region token or the tile route reads `product`. A product on a
  region that is not licensed is reported like any other.
- **A malformed product stops the server at startup,** as an unparsable configuration does: a
  `product` without `productIds`, an empty `productIds`, an entry with no `key` or an empty
  one, a `key` listed twice, or a `ttlGraceDays` that is not a whole number of days, zero or
  above.

Where it is in the code:

- `RegionProduct` and `RegionProductId` (`njord-model`) are the wire types.
  `RegionExportConfig` (`crates/njord-server/src/config.rs`) holds one, and
  `RegionManifestEntry` reports it.
- `ChartsConfig::load` refuses a malformed product (`ConfigError::Product`), which names the
  region.
- `LicensedRegion` in `crates/xtask/src/main.rs` carries the product, so staging's
  `REGION_XX` is rendered with `region_xx_yearly`.
- The manifest's conformance golden has the field as a recorded divergence, under decision
  D16.

### The manifest: licensed regions on request

Built on 2026-12-03, and in staging since that day.

`GET /v1/regions` leaves licensed regions out unless the caller asks for them:
`GET /v1/regions?includeRestricted=true` lists every region.

- **Why.** MX Mariner builds released before licensed regions existed read the manifest
  without the parameter and list every region in it as a download under their one
  subscription. Left out by default, a licensed region never reaches a build that cannot buy
  it or open it.
- **Who asks.** The key issuer, an app build that sells licensed regions, and njord's own site
  (`njord-web`).
- **What does not change.** `GET /v1/regions/{archive}` serves a licensed region's archive to
  a signed request whichever way the manifest was asked for. The manifest is still public:
  that a licensed region exists, and its name, coverage and product, are not secrets.
- **The parameter takes `true` alone.** Absent, or any other value, lists the public regions.
- **`WORLD` is always listed.** It is public whatever its flag says.
- Staging listed `REGION_XX` to every caller until 2026-12-03. The app builds installed from
  staging before that no longer see it, and neither does a key issuer that asks without the
  parameter.
- The handler is `manifest` in `crates/njord-server/src/handlers/regions.rs`, and `njord-web`
  asks with the parameter (`api::regions`).

### What stays plain

- `charts`, `chart_tiles` and `metadata`: outlines, names, scales and editions, the same
  metadata the online routes treat as public.
- `chart_txt` and `dsid_props` come from the licensed cells and stay plain too. The license terms
  do not name chart metadata as protected.

### Unchanged

- The archive is still a valid MBTiles file, served by the signed `GET /v1/regions/{archive}`
  with the same `Range` behavior and one SHA-256 in the manifest.
- A leaked archive is inert without its key.
- Bulk encryption happens once per export, never per download.

### Consequences

- A new key and fresh nonces per export mean an unchanged tile no longer has the same bytes in
  two exports or in two regions. That rules out any delta update or boundary-tile shortcut that
  compares blobs.
- Njord keeps a region's two newest archives and lists only the newest. The key issuer can derive
  the key of any archive from its name, including one njord no longer lists.

### Njord's own storage

Njord's storage is not encrypted at rest. PostGIS holds the decoded S-57, the tile cache holds
plain tiles (the variants made for a token among them), and uploaded cells sit in
`<chartTempData>/save` and `<chartTempData>/ingest` until they are ingested. Licensed data there
is protected by access control alone: who can reach the database and the server's disk, and the
routes above that refuse restricted charts.

## Verification

Tests run with `cargo test --workspace`; the `njord-db` and `njord-server` suites need the dev
PostGIS (`chart_server_db/`).

Staging and production hold no restricted chart while the stages are built, so nothing deployed
exercises a restricted path. Until the first restricted cell is ingested in staging, those paths
are checked in two places: the suites below, and a local build whose database holds real
restricted charts, driven through every route and the web UI
([Implementation checklist](#implementation-checklist)). What a deploy can confirm is the
opposite: that the unrestricted charts are served as before
([What the release changes](#what-the-release-changes-for-the-charts-there-today)).

**The restricted chart in a test is synthetic.** Every fixture is a NOAA cell with `DSID_AGEN`
550, which `unRestrictedProducers` lists, so every fixture is public.

- The public chart is a fixture cell, with `DSID_AGEN` 550.
- The restricted chart is written by the test through `Db`, with a `DSID_AGEN` that is not listed
  (9999 here) and a handful of features in layers the fixture cell also has. Its coverage lies
  inside the fixture cell's and its scale is larger, so in a tile they share it is drawn over
  the fixture cell and claims its area.
- `unRestrictedProducers` is `[550]`, as shipped: the `Db` under test is built with that list.
- **These suites own their database.** `charts.restricted` is a column, so a restricted chart in
  the shared `njord_rust_server_test` database would change the tiles, catalogs and counts every
  other `njord-server` test pins. The access suites seed a database of their own once per test
  binary and build their state on it with `state_with`. The `njord-db` tests already create one
  database per test (`migrated_db`).
- A test of the startup reconcile changes the list between two `Db` values on a database no
  other test uses.

**Charts the existing tests make by hand become restricted.** A chart with no `DSID_AGEN` is
public today because nothing restricts anything. Under this plan it is restricted, and every
existing test that writes a chart row itself writes it without one:

- `crates/njord-db/tests/charts.rs` and `change_events.rs` (`dsid_props` of `DSID_UPDN` alone),
  and `regions.rs` and `migrations.rs`, which insert with raw SQL and so get the column default;
- the `ZZ_TEST.000` chart in `crates/njord-server/tests/ingest.rs`;
- the conformance suite's chart in `conformance/test_api_09_mutations.py`, whose feature the
  suite then reads back unsigned.

Where the test means a public chart, it gets `"DSID_AGEN": 550`, or `restricted = false` in a raw
`INSERT`. For the conformance chart that changes a request body and the `dsid_props` echoed in
the response, both recorded in the frozen goldens: a `port` expectation, as for the other decided
divergences. The test helpers that build a `Db` (`Db::new` in `tests/common`) build it with
`[550]`.

**Real restricted cells are tested locally and never committed.** Njord is open source, and a
licensed S-57 cell cannot be in the repository. The synthetic chart above is the check that is
committed and runs everywhere. Real cells add what it cannot cover: the synthetic chart is
written through `Db`, so it never passes through `njord-s57` and ingest.

- `NJORD_RESTRICTED_CELLS` names a directory of restricted S-57 cells on the developer's machine.
  The suites that need it report that they were skipped and pass when it is unset.
- The directory must be outside the repository. A suite refuses a path inside it, so no
  `git add` can pick the cells up.
- Nothing derived from the cells is committed: no golden, no tile or archive, and no chart name,
  coordinate or attribute value in test code, fixtures or documents. The assertions are
  structural (a count is zero or not, a layer is present or absent, a blob opens or does not),
  and no suite names the cells' producer code. The shipped `[550]` already leaves them
  restricted.
- Each suite ingests into a database and a `chartTempData` of its own and removes both when it
  ends, pass or fail, so no decoded licensed data stays in the dev PostGIS or under `target/`.
- What these suites check: ingest reads the cell's `DSID_AGEN` as an integer and writes the chart
  `restricted`; an anonymous tile over the cell holds its outline and none of its features, and
  the admin's holds them; a licensed region over the cell exports encrypted with the cell in its
  catalog, and the manifest's `producerCodes` includes its producer; a public region over the
  same waters holds none of it; the tile route serves the holder of a token for that licensed
  region the admin's tile over the cell, and serves the public tile to a token that grants
  nothing there (another licensed region's, the public region's, an expired entry, a secret the
  server does not hold).
- The conformance suite never runs against these cells. The first deployed check is the first
  restricted cell in staging ([The first restricted cell](#the-first-restricted-cell)).

**Stage 1**

- `crates/njord-db/tests/migrations.rs`: a fresh database and a migrated version 4 database both
  end at version 6 with `charts.restricted` and `chart_layer_counts`. Migrated with `[550]`, the
  version 4 database's NOAA charts are `restricted = false` and its other charts `true`, and the
  reconcile that follows changes no row. Migrated with an empty list, every chart is `true`.
  Either way the migrated database holds a count row for every chart and layer its features had
  before the migration.
- `chart_layer_counts` equals
  `SELECT chart_name, layer, count(*), min(id), max(id) FROM features GROUP BY 1, 2` after each
  kind of write: an ingest, a second ingest of the same chart with fewer layers, a
  `POST /v1/geojson`, a chart delete, a `POST /v1/chart` that replaces a chart, and a nuke. An
  install that is rolled back leaves the counts as they were.
- `crates/njord-db/tests/charts.rs`: a chart is written public when its `DSID_AGEN` is in
  `unRestrictedProducers` and restricted otherwise, through ingest and through `POST /v1/chart`;
  a chart with no `DSID_AGEN` is restricted; with an empty list every chart is restricted; the
  startup reconcile flips rows in both directions when the list changes and reports that it did.
- A configuration without `unRestrictedProducers` loads, and under it an anonymous tile over a
  NOAA fixture cell holds its outline alone.
- A chart whose `DSID_AGEN` is a string or a fraction is not written by `POST /v1/chart`. With
  such a row put in the table directly, the reconcile returns an error, and both binaries exit
  on it without serving.
- `crates/njord-server/tests/export.rs`: with a restricted chart inside a region, the region's
  archive holds it in no tile, `charts` row or `chart_tiles` row, and the public chart beneath it
  is drawn where it would have been. Ingesting or deleting the restricted chart does not mark
  the region stale.
- A configuration with `regionExports[].restricted` true fails startup with an error naming the
  region, and nothing is exported.
- `crates/njord-server/tests/tiles.rs`: with a restricted chart in the tile, an anonymous tile
  holds its `PLY` outline with `restricted = true`, none of its features, and the smaller-scale
  public chart or base map where it would have been drawn. `info=true` lists none of its
  features.
- `GET /v1/geojson` answers an empty 401 without a valid admin signature, for a public chart and
  for a restricted one. With one it answers as it does today, restricted charts included.
- `GET /v1/feature/layer/{layer}`, for a layer with features in a public chart and in a
  restricted one: an unsigned request pages through the public chart's features alone, and a
  signed one through both charts'. Every page of both reports the same `totalUnrestricted` and
  `totalRestricted`, which are each chart's count of that layer. An expired or malformed
  signature gets the unsigned pages, not a 401. An unknown layer is an empty page with both
  totals 0.
- `GET /v1/feature/lnam/{lnam}` for a restricted chart's feature is an empty 404 unsigned and
  the feature when signed. For an `LNAM` that a public and a restricted chart both carry, an
  unsigned request gets the public chart's feature.
- A signed `/v1/feature` response carries `Cache-Control: private`, and an unsigned one does
  not.
- `crates/njord-db/tests/restricted.rs`: `find_layer_positions_page` and `find_feature` with
  `include_restricted` false and true, and the two totals.
- Paging jumps over runs of restricted features: with a public chart's features before and
  after two runs of 400 restricted ones, and a public chart whose id range spans them all, the
  anonymous pages hold every public feature in id order, each page full, and a page that starts
  inside a restricted run begins at the next public feature.
- `njord-server` and `njord-ingest`, run as processes against a database, exit with a failure
  status and never listen when a chart cannot be classified, and when a region is flagged
  `restricted`.
- A tile requested with a valid admin signature holds the restricted chart's features and
  carries `Cache-Control: private`; `info=true` lists them, with the same header. The same tile
  with an expired or malformed signature is the public tile, not a 401.
- The same `z/x/y` requested with an admin signature and anonymously produces two cache files,
  `tiles/restricted/{z}/{x}/{y}.mvt` and `tiles/{z}/{x}/{y}.mvt`, and neither is served for the
  other. `GET /v1/cache` counts the public one only, and `DELETE /v1/cache` removes both.
- The web UI's layer browser loads without a sign-in, shows both totals, and says that the
  restricted charts' features need a sign-in when there are any. Signed in, it lists them.
- `GET /v1/chart?name=` reports `restricted` for both kinds of chart.
- The `PLY` style layer draws `CHRED` for `restricted = true` and `CURSR` otherwise, in every
  theme.
- `crates/njord-server/tests/openapi.rs`: the path list is unchanged, and the new fields appear
  in the schemas.
- The conformance goldens (`conformance/`) were recorded from the retired Kotlin server and are
  frozen. `Chart` gaining `restricted`, the layer page gaining its two totals
  (`feature_layer_BOYLAT`, `feature_layer_TOPMAR`, `feature_layer_unknown`), the `PLY` style, the
  `PLY` tile property and the 401 from the unsigned `GET /v1/geojson` specs
  (`test_api_04_charts.py`, `test_api_07_auth.py`) are decided divergences, each recorded as a
  spec's `port` expectation, under decision D16 in `docs/TEST_COVERAGE_AUDIT.md`. The unsigned
  `/v1/feature` specs keep their recorded status. A `port` block that changes a member or two of
  a large body (a style, a tile, a chart) is a `body_patch`: JSON pointers and values applied to
  the recorded body, which both `conformance/lib/engine.py` and the in-process replay
  (`crates/njord-server/tests/conformance.rs`) understand.
- The Rust fixtures under `testdata/` that the change touches (`db/schema.json`, the `PLY`
  outline in `symbology/style/*` and `geo/tiles/*`) have their expected values edited in place
  and name D16, as `testdata/README.md` prescribes for a deliberate behavior change.
- `crates/njord-model/tests/golden.rs` round-trips those frozen bodies through the wire types,
  and a type with a new field no longer round-trips to the recorded JSON. The test adds the
  port's fields (`restricted`, `totalUnrestricted`, `totalRestricted`, and in stage 2 the
  manifest's `restricted` and `producerCodes`) to the recorded body first, as `unmask` already
  substitutes masked values.

**Stage 2**

The licensed-archive cases are in `crates/njord-server/tests/access.rs`, on a database of their
own with the fixture cell, the synthetic restricted chart and a second restricted chart of
another producer that lies inside the tile and outside both regions.

- `crates/njord-server/tests/export.rs`: a region with `restricted = false` exports
  byte-compatibly with today's layout (`njord:schema_version` 1, gzip blobs), and none of its
  tiles, `charts` rows or `chart_tiles` rows holds a restricted chart, including one that lies
  within a tile's bounds.
- A region with `restricted = true` holds the restricted chart in its catalog and tiles, declares
  `njord:schema_version` 2 with `njord:encryption` and `njord:key_id`, and holds only `MXT1`
  blobs in `tiles`. Each opens with the key derived from `regionKeyMaster` and the archive file
  name and gunzips to the bytes of the tile a request that may see restricted charts is served.
  It does not open with another archive's key, or with the key of the same name under another
  master.
- Every export has its own key: a second export of the region has another file name, key id and
  key, and the first archive's key opens none of its blobs.
- `crates/njord-server/src/regions/seal.rs`: the shared test vectors seal to their blobs byte
  for byte and open; an altered blob does not open; two seals of one tile differ.
- With a region flagged `restricted` and `regionKeyMaster` absent or not 32 bytes, `njord-server`
  and `njord-ingest`, run as processes, exit with an error naming the region and never listen,
  and a `njord-server` with `enableIngestion` off listens. `export_region` called directly in
  that state fails and leaves no archive, no `.producers` sidecar and no `.tmp` file.
- An export that fails after its tiles are written (the archive's final name is taken, so the
  rename fails) leaves no `.producers` sidecar and no `.tmp` file.
- The manifest reports `restricted` true for a licensed region and false for a public one,
  before and after the first export, and false for `WORLD` whatever its flag.
- `crates/njord-server/tests/regions.rs`: a region does not claim another's archives. With
  regions `A` and `A_B`, each manifest entry names its own archive, and pruning `A` removes none
  of `A_B`'s files. A file named `A_notastamp.mbtiles` is neither listed nor pruned.
- The manifest goldens and `testdata/regions/manifest.json` gain `restricted` and
  `producerCodes`, and `testdata/regions/timestamps.json` loses its prefix-overlap and
  unparsable-stem cases: decided divergences from the recorded Kotlin behavior, handled as
  stage 1's are.
- The manifest reports `producerCodes` for an exported region, including the producer of a chart
  that lies within a tile's bounds but outside the region's coverage, which the region's catalog
  does not hold. It is `null` before the first export and for an archive without the sidecar.
  Pruning an archive removes its `.producers` sidecar.
- A restricted chart written after both regions were exported makes the licensed region stale
  and not the public one.
- The export leaves the tile cache untouched.
- `cargo xtask secrets` writes `regionKeyMaster` only when the environment has one, masks it in a
  dry run, and refuses a value that is not the base64 of 32 bytes.

**Stage 3**

- Unit tests for the token: valid, expired, tampered, signed with another secret, `alg` other
  than `HS256`, wrong `iss`, malformed in every part, and no secret configured. Each failure
  yields no regions and never an error response.
- With two secrets configured, a token signed with either is valid. With the first removed, a
  token signed with it yields no regions.
- A token entry is dropped when its region is unknown, is not licensed, or has an `exp` in the
  past, and the rest of the token still counts.
- With a token for one licensed region: a tile inside its coverage holds the restricted charts'
  features, a tile outside it is the public tile, and a tile sharing only its boundary counts as
  inside.
- With a token for two regions whose `exp` differ, after the earlier one passes: tiles in that
  region are public and tiles in the other still hold restricted charts.
- A low-zoom tile that intersects the region draws restricted charts beyond the region's
  polygon, as the region's archive tile at that coordinate does.
- A licensed region whose coverage does not parse fails startup.
- A request with a token gets `Cache-Control: private` on a tile in its region; the same tile
  requested anonymously gets the public tile with no `Cache-Control`. Both responses, and every
  other tile response, carry `Vary: Authorization`.
- A cross-origin preflight asking for `Authorization` is still an empty 403.
- A request that carries forwarded host and scheme headers gets a style and a TileJSON whose
  URLs name that origin, and a tile request with a token made that way is served as the same
  request made directly.
- A tile in a token's region is served from the cache file the admin's request wrote.
- `info=true` lists the features of exactly the charts the tile draws for the same request.
- With a valid token and no admin signature, `GET /v1/geojson` answers 401, and
  `GET /v1/feature` answers as it does for an anonymous request, restricted charts left out.

## Implementation checklist

The sections are in order, and none starts before the one above it is ticked. The three stages
are built and proven locally. Only then is anything released: staging takes all three in one
release, a restricted cell is proven there, and production is promoted last
([Order of work](#order-of-work)). No restricted chart is ingested in staging or production
before all three stages run there. A box is ticked when its change is merged with its tests.
The section named in parentheses is where this document specifies the item.

### Stage 1: restriction, refusal and admin access

Built on 2026-11-24 and proven locally on 2026-11-25. It is not released on its own.

**Configuration and startup** ([1. Configuration](#1-configuration))

- [x] `unRestrictedProducers` on `ChartsConfig`, default `[]`.
- [x] `"unRestrictedProducers": [550]` in `crates/njord-server/resources/config/application.json`,
      `deploy/k8s/application.json` and the ConfigMap in `deploy/k8s/chart_server.yaml`.
- [x] `regionExports[].restricted` on `RegionExportConfig`, default `false`.
- [x] Startup fails, naming the region, when any region is flagged `restricted`, in
      `njord-server` and `njord-ingest`. Stage 2 has since replaced this with its key check.

**Database** ([2. Schema](#2-schema-chartsrestricted), [3. Models](#3-models))

- [x] Migration 5 (`charts.restricted`, `chart_layer_counts`) and migration 6 (the table's
      `min_id` and `max_id`, and its fill), the same schema in `INITIAL_SCHEMA`, and
      `CURRENT_VERSION` 6.
- [x] `Db::find_layer_positions_page` reads a layer inside the id windows of the charts the
      request may see, so a page never reads the features of other charts.
- [x] The function that rewrites one chart's `chart_layer_counts` rows, called from
      `FeatureInstall::commit`, `Db::geojson_insert` and `Db::insert_feature`
      ([Feature counts per chart and layer](#feature-counts-per-chart-and-layer)).
- [x] `Db` holds the unrestricted producer list, set where the server builds it (`connect`);
      empty when none is given.
- [x] Migration 5's action classifies the charts already there from that list.
- [x] The `INSERT INTO charts` statement derives `restricted`; a non-integer `DSID_AGEN` fails
      the insert.
- [x] The startup reconcile: run after `migrate` in both binaries, fatal on error. When it
      changes a row it clears the tile cache and every region's export state except `WORLD`,
      and wakes the export worker.
- [x] `ChartInfo` gains `restricted`, selected by `Db::find_chart_info`.
- [x] `Db::find_layer_positions_page` and `Db::find_feature` take `include_restricted`; the page
      carries the two totals, read from `chart_layer_counts`.
- [x] `Db::find_charts_in_region`, `Db::region_needs_rebuild` and `Db::regions_containing_chart`
      take the region's flag, which every stage 1 caller passes as false.

**Wire types** ([3. Models](#3-models))

- [x] `Chart.restricted`, written through `CHART_COLUMNS` and `chart_from_row`.
- [x] `LayerQueryResultPage.total_unrestricted` and `total_restricted`, always present.
- [x] `cargo check -p njord-model --target wasm32-unknown-unknown` passes.

**Tiles** ([4. The tile encoder](#4-the-tile-encoder), [6. Request access](#6-request-access),
[7. The tile cache](#7-the-tile-cache))

- [x] `chart_access.rs`: the `ChartAccess` extractor with its admin half, `sees_restricted_in`
      and `is_admin`. An anonymous request is `Regions` with no region.
- [x] `include_restricted` threaded through `tile`, `info`, `archive_tile`, `chart_inputs` and
      `add_charts`; `eligible` tests it in both places.
- [x] Each `PLY` outline carries `restricted`.
- [x] `archive_tile` always gets `include_restricted` false.
- [x] The tile handler takes `ChartAccess` and sets `Cache-Control: private` on a tile or an
      `info=true` response made with `include_restricted` true.
- [x] `TileCache::get` and `put` take `include_restricted`; a tile made with it true is stored
      under `tiles/restricted/`.
- [x] The tile route's `#[utoipa::path]` documents the optional `signature`.

**Feature routes** ([5. Routes that return feature data](#5-routes-that-return-feature-data))

- [x] `GET /v1/geojson` takes `Signed`, with `security` and the 401 in its `#[utoipa::path]`.
- [x] `GET /v1/feature` takes `ChartAccess`, passes `is_admin()` to both queries, and sets
      `Cache-Control: private` for the admin. Its `#[utoipa::path]` gains the optional
      `signature` and the new fields.

**Style** ([8. The coverage outline's color](#8-the-coverage-outlines-color))

- [x] The `PLY` layer's `line_color` is the `case` expression; the style goldens are updated.

**Web UI** ([9. Clients](#9-clients))

- [x] The layer browser sends the stored signature, shows both totals, and says when restricted
      charts' features need a sign-in.
- [x] The map adds `signature` to tile requests through `transformRequest` when signed in.
- [x] The chart page shows `restricted`.
- [x] `cargo clippy -p njord-web --target wasm32-unknown-unknown -- -D warnings` passes.

**Tests** ([Verification](#verification))

- [x] The access suites' fixture: a database of their own, a fixture cell, and the synthetic
      chart with producer 9999.
- [x] The existing tests' hand-made charts carry `"DSID_AGEN": 550` (or `restricted = false` in a
      raw `INSERT`) where they mean a public chart, and the test helpers build `Db` with `[550]`.
- [x] Every stage 1 case in [Verification](#verification), in `crates/njord-db/tests/restricted.rs`,
      `migrations.rs` and `regions.rs`, and `crates/njord-server/tests/access.rs`, the two
      binaries run as processes among them.
- [x] The web UI in a browser, logged out and logged in, against a local build whose database
      holds real restricted charts (2026-11-25, headless Chrome): the layer page's totals,
      notice, list and paging; the chart page's `Restricted` row; the map's tile requests,
      signed only while logged in and answered `Cache-Control: private`, with the style,
      TileJSON, sprite and glyph requests never signed.
- [x] Every route against that same local build and its 2,168 restricted charts of three
      producers (2026-11-25): one chart of each producer on the chart, tile, `info=true`,
      `/v1/feature` and `/v1/geojson` routes, anonymous, with a bad signature and as the admin,
      and 400 anonymous pages of a layer holding no restricted chart's feature. This is what
      found the slow anonymous page that the id ranges fix.
- [x] The same local database on the build with migration 6 (2026-11-25): the database is at
      version 6, `chart_layer_counts` equals a live count of `features` in every row, and the
      first anonymous page of `SOUNDG` answers in 27 to 38 ms, where it took 2.3 to 4.6 s. The
      route and browser checks above pass again on that build.
- [x] The local suites behind `NJORD_RESTRICTED_CELLS` for ingest and tiles, refusing a path
      inside the repository and removing their database and `chartTempData`.
- [x] `port` expectations for the conformance divergences, and the model golden test adding the
      port's fields before its round trip.
- [x] `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` pass.
- [x] The conformance suite passes: 243 of 243 against the stage 1 server on a fresh database.
      `test_api_13_change_reports.py::test_upload_and_delete_are_recorded` had failed on a
      count read before its own delete; the assertion now reads the report fetched after it.

**Documentation**

- [x] `unRestrictedProducers` and `regionExports[].restricted` in the configuration table of
      `README.md` and `CLAUDE.md`; the stage in `RELEASE_NOTES.md`, with the unsigned
      `GET /v1/geojson` 401 called out.

### Stage 2: encrypted archives

Built on 2026-11-25. It is not released on its own.

**Configuration and startup** ([1. Configuration](#1-configuration), [Keys](#keys))

- [x] The `chacha20poly1305` (0.10) and `hkdf` (0.12) crates, the lines that share the server's
      `sha2` 0.10.
- [x] `regionKeyMaster` on `ChartsConfig`, in a type whose `Debug` does not print it.
- [x] `cargo xtask secrets` delivers `regionKeyMaster` from `NJORD_<ENV>_REGION_KEY_MASTER`,
      optional and masked in a dry run.
- [x] Stage 1's startup refusal is removed. A process that runs the export worker fails to
      start, naming the region, when a region is flagged `restricted` without a 32-byte master.

**Archive files** ([Region names and archive files](#region-names-and-archive-files))

- [x] `Regions::archives_for_region` matches `<region>_<stamp>.mbtiles` exactly, and
      `Regions::archive_timestamp` is `None` without the `<region>_` prefix.
- [x] `testdata/regions/timestamps.json` loses its prefix-overlap and unparsable-stem cases.

**Export** ([Offline region archives](#offline-region-archives))

- [x] Each region's flag reaches `Db::find_charts_in_region`, `Db::region_needs_rebuild`,
      `Db::regions_containing_chart` and `archive_tile`.
- [x] `archive_tile` returns the producer codes of the charts it drew, beside the bytes.
- [x] The archive key and key id are derived from `regionKeyMaster` and the final archive name.
- [x] A licensed region's tiles are sealed as `MXT1` blobs. The export fails rather than write a
      plain one.
- [x] A licensed region's metadata: `njord:schema_version` 2, `njord:encryption` and
      `njord:key_id`. A public region's is unchanged.
- [x] `<archive>.producers` is written before the rename, removed when the export fails, and
      pruned with its archive.
- [x] The blob test vectors are checked in as `testdata/regions/mxt1_vectors.json`, written with
      libsodium.

**Manifest** ([The manifest](#the-manifest-restricted-and-producercodes))

- [x] `RegionManifestEntry` gains `restricted` and `producerCodes`; `Regions::manifest` fills
      them; `njord-model` still builds for `wasm32-unknown-unknown`.

**Tests** ([Verification](#verification))

- [x] Every stage 2 case in [Verification](#verification).
- [x] The local `NJORD_RESTRICTED_CELLS` suite covers a licensed and a public region over a
      cell. It has run on public fixture cells standing in for restricted ones; its run on the
      real cell files is a box of
      [All three stages, proven locally](#all-three-stages-proven-locally).
- [x] The manifest goldens and `testdata/regions/manifest.json` updated; `cargo test --workspace`,
      both clippy runs and the conformance suite (244 of 244 on a fresh database) pass.

**Documentation and handover**

- [x] `regionKeyMaster` in the configuration tables and in `deploy/k8s/README.md`; the stage in
      `RELEASE_NOTES.md`.
- [x] The test vectors handed to MX Mariner for its decryptor (2026-11-25): copied to
      `contract/testdata/mxt1_vectors.json` in the MX Mariner repository, where `:contract`'s
      `Mxt1VectorsTest` opens every one with the JDK's cipher and compares the copy with this
      repository's file. The decryptor is one Kotlin implementation behind both readers
      (`:clientcore`'s `Mxt1`, built on 2026-12-03), and its tests open every vector of that
      copy (`restricted_charts.md` §6).

### Stage 3: region tokens

**Configuration and startup** ([1. Configuration](#1-configuration))

- [x] `chartAccessJwtSecrets` (in a type whose `Debug` does not print it) and
      `chartAccessJwtIssuer` on `ChartsConfig`.
- [x] `cargo xtask secrets` delivers `chartAccessJwtSecrets`, optional and masked in a dry run.
      It reads `<PREFIX>_CHART_ACCESS_JWT_SECRETS`, comma-separated, and refuses a secret
      shorter than 32 characters.
- [x] The licensed regions' coverage is parsed at startup and kept in `AppState`
      (`licensed_regions`); one that does not parse fails startup.

**Request access** ([6. Request access](#6-request-access))

- [x] Token verification against every configured secret: `alg`, `exp`, `iss`, and no 500 for
      any malformed input (`crates/njord-server/src/region_token.rs`).
- [x] `ChartAccess::Regions` holds the kept regions; `sees_restricted_in` intersects the tile's
      envelope with their coverage.
- [x] Every response of the tile route carries `Vary: Authorization`.
- [x] `cors.rs` is unchanged, and a test pins the 403 for a preflight asking for
      `Authorization`.
- [x] The tile route's `#[utoipa::path]` documents the optional bearer token
      (the `region_token` security scheme).

**Tests** ([Verification](#verification))

- [x] Every stage 3 case in [Verification](#verification), the forwarded-origin case among
      them: the token's unit tests in `region_token.rs`, one of them on a token minted outside
      njord, and the route cases in `crates/njord-server/tests/access.rs`.
- [x] `cargo test --workspace`, both clippy runs and the conformance suite pass (2026-11-25;
      the conformance suite 244 of 244 on a fresh database).

**Documentation**

- [x] `chartAccessJwtSecrets` and `chartAccessJwtIssuer` in the configuration tables and in
      `deploy/k8s/README.md`; the stage in `RELEASE_NOTES.md`.

### All three stages, proven locally

The finished tree, before anything is released. The local build runs on the local development
database, the one place that holds restricted charts
([Verification](#verification)).

Proven on 2026-11-28.

- [x] Every box of the three stages above is ticked.
- [x] `cargo test --workspace`, both clippy runs and the conformance suite pass on the finished
      tree (2026-11-28; the conformance suite 244 of 244 on a fresh database). The
      `application.json` that is checked in is the one these suites run on: `WORLD` and
      `REGION_04`, both public, and no `regionKeyMaster`. A development configuration with
      licensed regions and a master is a local `CHART_SERVER_OPTS`. With a master in the
      checked-in file, the tests of a licensed region without one fail (in `tests/access.rs`,
      the two binaries run as processes among them), and with other regions there the replayed
      manifest golden fails.
- [x] The route and browser checks made for stage 1 on 2026-11-25 pass again on the finished
      build: every restricted producer's charts refused to an anonymous request and served to
      the admin, and the web UI logged out and logged in. Run on 2026-11-28 with the release
      build on the development database (2,168 restricted charts of three producers beside
      7,280 NOAA charts): one chart of each producer on the chart, tile, `info=true`,
      `/v1/feature` and `/v1/geojson` routes, anonymous, with a bad signature and as the admin;
      400 anonymous pages each of `SOUNDG` and `BOYLAT` holding no restricted chart's feature,
      the first `SOUNDG` page in about 30 ms. In headless Chrome, logged out, logged in through
      the Login button and logged out again: the layer page's totals, notice, list and paging;
      the chart page's `Restricted` row for a restricted and for a public chart; the map's tile
      requests, signed only while logged in and answered `Cache-Control: private` then, with
      `Vary: Authorization` always, and the style, TileJSON and content requests never signed.
- [x] A licensed region defined locally over restricted charts exports an encrypted archive that
      opens with the key derived from `regionKeyMaster` and its file name, and a public region
      over the same waters holds no restricted chart. The manifest reports `restricted` and
      `producerCodes` for both. Run on 2026-11-28 on the development database, with two regions
      of one coverage, over waters that hold 83 restricted charts and 126 NOAA
      charts. The public region's name is the licensed one's with a suffix, and each manifest
      entry names its own archive.
      - The licensed archive declares `njord:schema_version` 2, `njord:encryption` `MXT1` and
        its key id, and holds 5,122 tiles, every one an `MXT1` blob. Each was opened outside
        njord, by libsodium with an HKDF written out by hand, under the key derived from the
        master and the file name. 2,769 of them draw restricted charts, and 40 of those,
        picked at random, are byte for byte the tile the admin is served online. The key of
        another archive name, and of the same name under another master, opens nothing.
      - The public archive declares `njord:schema_version` 1 and holds 2,134 gzip tiles. Its
        catalog is the 126 NOAA charts, no tile draws a restricted chart, and 40 tiles picked
        at random are byte for byte the anonymous tile online.
      - The manifest reports `restricted: true` and three producer codes, 550 among them, for
        the licensed region, and `restricted: false` and `[550]` for the public one.
- [x] A token minted locally for that region, with a secret in `chartAccessJwtSecrets`, shows
      the restricted charts in the region's tiles and in no tile outside it. An expired entry,
      a wrong secret and a region that is not licensed show none. Run on 2026-11-28 against the
      same build, with `chartAccessJwtIssuer` set and the tokens minted outside njord (Python's
      `hmac`): a tile in the region is the admin's tile byte for byte, with
      `Cache-Control: private`, and three tiles outside it that hold restricted charts are the
      public tile byte for byte. The public tile is also what these get: an expired entry in a
      token that is still valid, an expired token, a wrong secret, the public region's name, an
      unknown region, no region, another issuer, `alg` `none`, a tampered payload and a string
      that is no token. With the token, `GET /v1/feature` answers as to anyone and
      `GET /v1/geojson` is a 401; the tile cache holds the tile's two variants; and a
      cross-origin preflight asking for `Authorization` is an empty 403.
- [x] The `NJORD_RESTRICTED_CELLS` suites pass against the real cell files, for all three
      stages (2026-11-28): 15 cells of three producers, one of every usage band each producer
      supplies. The suite gained its stage 3 cases for this run: over each cell, the tile route
      serves a token for the licensed region the admin's tile, and serves the public tile to a
      token of another licensed region, of the public region, with an expired entry, and
      signed with a secret the server does not hold. Its database and directories were gone
      when it ended.

### Staging: one release of all three stages

The first release of any of this work. Staging holds only NOAA charts when it is made, and still
does when this section is ticked.

- [x] Every box above is ticked.
- [x] Every staging chart carries `DSID_AGEN` as the integer 550, read through
      `GET /v1/chart?name=` as production's were on 2026-11-24: 1,245 of 1,245 on 2026-11-29,
      before the deploy and after it.
- [x] Staging's configuration holds `"unRestrictedProducers": [550]` before the image that reads
      it is deployed. The ConfigMap in `deploy/k8s/chart_server.yaml` has it, and the deploy
      applied it with the image: the rendered manifest and the cluster do not differ.
- [x] Production's configuration holds it too, before staging is deployed: any promote from
      then on brings the stages to production ([Production is last](#production-is-last)).
      Applied on 2026-11-29 (`cargo xtask --env production --execute apply chart`), after
      staging's deploy and not before it; no promote was run in between. Production's
      `njord-config` holds the key, and the rendered manifest and the cluster do not differ.
      The image production runs ignores the key, so its pods were not restarted.
- [x] Deployed to staging with no ingest running (`cargo xtask --execute deploy`), on
      2026-11-29: image `2026-11-29-bfea5bf6`. Staging had no CronJob or Job, nothing in `save/`
      or `ingest/`, and an ingest pod idle since 2026-11-24. Migrations 5 and 6 took 3 seconds.
- [x] Staging serves its NOAA charts as before: `GET /v1/chart?name=` reports
      `restricted: false`, an anonymous tile still draws the chart, and all three rows of
      [What the release changes](#what-the-release-changes-for-the-charts-there-today) hold. A
      re-exported region reports `producerCodes` `[550]`, and its archive still installs in the
      app. `--compare-url` against production shows only those differences. **All of it held
      on 2026-11-29.** The install was checked by hand, with a build of the MX Mariner app
      that reads staging's region list and downloads through staging's backend: a region
      installed.
      - `GET /v1/chart?name=` reports `restricted: false` for all 1,245 charts, and four charts
        read before and after the deploy differ by that key alone.
      - Four tiles read before the deploy are byte for byte the same after it. 40 tiles picked
        at random over 40 charts all draw chart features, and each of their 42 `PLY` outlines
        carries `restricted: false`. The style draws that in the color production draws every
        outline in.
      - Every tile response carries `Vary: Authorization`, and none `Cache-Control: private`. A
        string that is no token and a signature that does not verify get the public tile.
      - An unsigned `GET /v1/geojson` is an empty 401, with parameters and without. A page of
        `GET /v1/feature/layer/{layer}` carries its totals, with `totalRestricted` 0.
      - `GET /v1/regions` reports `restricted: false` for all ten regions, and `producerCodes`
        `null` with the archives of 2026-11-24 unchanged. `REGION_04`, which holds a full set
        of charts in staging, and `REGION_07`, which holds one, were re-exported, and each
        reports `[550]`. Each archive declares `njord:schema_version` 1 and has the schema, the
        catalog and the gzip tiles, at the same coordinates, of the archive it replaced.
        `REGION_04`: 758 charts and 13,507 tiles, of which 4,154 are byte for byte the same.
        Of the 9,353 others, 1,500 picked at random were decoded: 1,499 differ by
        `restricted: false` on their `PLY` outlines alone, and one also lists the same polygons
        of a feature in another order. `REGION_07`: one chart and 68 tiles, 21 the same, 46
        differing by the outline property alone, and one that also lists the 78 polygons of an
        `ADMARE` feature in another order. A download is still a 401 without the admin's
        signature.
      - `--compare-url` against production: 37 differences, each one of the above. The style's
        `PLY` line color is an expression (28), `GET /v1/chart` carries `restricted` (1), a
        layer page its two totals (3), an unsigned `GET /v1/geojson` is a 401 (3), a manifest
        entry carries `restricted` and `producerCodes` (1), and `producerCodes` is `null` for
        the archives not yet re-exported (1).

### The first restricted cell, in staging

Production still runs today's image ([The first restricted cell](#the-first-restricted-cell)).

- [x] Every box of [Staging](#staging-one-release-of-all-three-stages) is ticked: all three
      stages run in staging. On 2026-12-03 `njord-chart-dep` and `njord-ingest-rs` both run
      image `2026-11-29-bfea5bf6`.
- [x] The cell's producer code is not in `unRestrictedProducers`. Staging's `njord-config`
      holds `[550]` on 2026-12-03, and the 30 cells ingested carry `DSID_AGEN` 540 (8),
      1810 (12), 180 (2), 2030 (2), 7453 (2), 12083 (2) and 65535 (2).
- [ ] The new licensed region is in staging's `regionExports` with `restricted: true`, and
      `regionKeyMaster` is set for the exporting process and held by the key issuer.
      - Njord's half held on 2026-12-03. Staging's `njord-config` lists `REGION_XX` with
        `restricted: true`, `admin-secret-json` holds a `regionKeyMaster` of 32 bytes, and
        `njord-ingest-rs` started on them and exported the region.
      - The key issuer's half did not: the Secret of mxmariner.com's staging backend
        (`mxmariner-regions-secrets`) holds no master.
- [ ] `chartAccessJwtSecrets` holds a secret the key issuer mints with.
      - Njord's half held on 2026-12-03: `admin-secret-json` holds one secret, of 44
        characters, and njord honors a token signed with it. `chartAccessJwtIssuer` is not
        set, so `iss` is not checked.
      - The key issuer's half did not: `mxmariner-regions-secrets` holds no such secret, and
        nothing mints with it yet.
- [x] The cell is ingested. Staging holds 1,275 charts on 2026-12-03: the 1,245 NOAA charts
      and 30 test cells from other producers (`GB*`, `AA*`, `AML*`, `IC3*`, `2J*`,
      `1B5X01NE`).
- [x] `GET /v1/chart?name=` reports it `restricted`: `true` for all 30, and `false` for all
      1,245 NOAA charts, read on 2026-12-03.
- [x] An anonymous tile over it holds its outline and none of its features, and
      `GET /v1/feature` leaves its features out and counts them in `totalRestricted`. **All
      of it held on 2026-12-03.**
      - Six tiles, each over a cell of a different producer or scale (`GB4X0000`, `GB5X01SW`,
        `AA5STNDR`, `AA2OVRVU`, `2J5X0001`, `AMLDEU7U_NKKK5427`): the anonymous tile holds the
        base map and, where an outline crosses it, `PLY` features with `restricted: true`,
        and no chart layer. Its `?info=true` is `[]`. It carries `Vary: Authorization` and no
        `Cache-Control: private`. A bearer that is no token gets the same bytes.
      - `GET /v1/feature/layer/{layer}`: `DEPARE` reports `totalRestricted` 1,127, `SOUNDG`
        2,024, `LIGHTS` 258 and `NEWOBJ` 116. Every anonymous page of `NEWOBJ` was read: 32
        features, its `totalUnrestricted`, none from a restricted chart. `TS_PAD`, `ARCSLN`
        and `M_PROD`, which only restricted charts hold, serve no item and report 12, 8
        and 4.
      - `GET /v1/feature/lnam/{lnam}` for a feature of `GB4X0000` is a 404, with no
        signature and with a bearer that is no token. An unsigned `GET /v1/geojson` for the
        chart is a 401.
- [x] The admin's tile holds its features. On 2026-12-03 the same six tiles, signed, hold the
      cells' chart layers (43 layers over `GB4X0000` at zoom 12, 44 over `GB5X01SW` at zoom
      13) and the same `PLY` outlines, their `?info=true` names the chart, and each carries
      `Cache-Control: private`. The signed feature routes serve the restricted features: all
      148 of `NEWOBJ`, and the `GB4X0000` feature by its `LNAM`.
- [x] The licensed region is re-exported: the manifest reports `restricted: true` and the
      producer in `producerCodes`, and the archive declares `njord:schema_version` 2. **All
      of it held on 2026-12-03**, for `REGION_XX_2026-12-03T15-07-03.mbtiles`, the region's
      first export.
      - `GET /v1/regions` reports `REGION_XX` with `restricted: true` and `producerCodes`
        `[180, 540, 1810, 2030, 7453, 12083, 65535]`. The archive is a 401 without the
        admin's signature, and with it has the manifest's size and SHA-256.
      - Its metadata declares `njord:schema_version` 2, `njord:encryption` `MXT1` and
        `njord:key_id` `c7f23e30`, the first 4 bytes of the SHA-256 of its file name.
      - Its catalog holds the 30 restricted cells and no other chart, with the manifest's
        seven producers.
      - All 541 tiles are `MXT1` blobs carrying that key id. Each one opens with the key
        derived from the master in staging's `admin-secret-json` and the file name, by a
        reader written apart from njord and checked against
        `testdata/regions/mxt1_vectors.json`, and none opens with another master. 351 of them
        hold chart layers.
- [x] The public regions over the same waters hold none of it. On 2026-12-03 `WORLD` is the
      only public region there: no coverage of `REGION_01` to `REGION_09` meets the bounds of
      a restricted cell. Neither the cells' ingest nor the export of `REGION_XX` re-exported a
      public region, and every public archive is the file it was before. `WORLD`'s, of
      2026-11-24, declares `njord:schema_version` 1, has an empty catalog, and holds 5,461
      gzip tiles of base map layers alone. Staging therefore has no public region whose
      charts overlap a restricted cell, which only the local proof covers
      ([All three stages, proven locally](#all-three-stages-proven-locally)).
- [x] A token for the region shows the chart online, and a token for no region does not.
      **Both held on 2026-12-03**, over the six tiles of the anonymous check, with tokens
      signed for the check with the secret in staging's `admin-secret-json`, not by the key
      issuer.
      - A token naming `REGION_XX` gets the tile the admin gets, layer for layer, with
        `Cache-Control: private`, and its `?info=true` names the chart.
      - Each of these gets the anonymous tile, byte for byte: a token with no region, one
        naming the public `REGION_04`, one naming a region njord does not know, one whose
        `REGION_XX` entry has expired, one that has expired itself, and one for `REGION_XX`
        signed with another secret.
      - The `REGION_XX` token opens nothing else: `GET /v1/feature/layer/TS_PAD` serves no
        item, `GET /v1/geojson` is a 401, and a tile of NOAA charts is the anonymous one.

### Region products

Built on 2026-12-03 ([The manifest: `product`](#the-manifest-product),
[The manifest: licensed regions on request](#the-manifest-licensed-regions-on-request)). The key
issuer and the apps read both, so they are released to staging before that work is tested
there. Production's manifest hides licensed regions before it has one.

- [x] `RegionExportConfig` parses `product`, and a malformed one stops the server at startup
      (`a_malformed_region_product_is_refused` in `tests/behaviour.rs`).
- [x] `GET /v1/regions` reports `product` as configured, and `null` for a region without one;
      the OpenAPI document describes it (`tests/openapi.rs`).
- [x] `cargo xtask` renders staging's `REGION_XX` with `region_xx_yearly`, and production's
      manifest gains nothing but the `null` (`only_staging_has_a_licensed_region`).
- [x] `GET /v1/regions` leaves licensed regions out, and `?includeRestricted=true` lists them
      ([The manifest: licensed regions on request](#the-manifest-licensed-regions-on-request));
      `njord-web` asks with it (`the_manifest_lists_licensed_regions_only_on_request` in
      `tests/behaviour.rs`).
- [x] `product` in the configuration table of `CLAUDE.md`, and both changes in
      `RELEASE_NOTES.md`.
- [x] The conformance suite passes: 245 of 245 against a local server on a fresh database
      (2026-12-03, build `2026-12-03-eed075d8`). Its regions module gained a `port_only` test
      and a third patched field. The new test also passed against staging that day, with
      `REGION_XX` configured.
- [x] Deployed to staging (2026-12-03, image `2026-12-03-2949b638`): `GET /v1/regions` lists the
      ten public regions, each with `product` `null`, for no parameter and for
      `includeRestricted=false` and `=TRUE`. `?includeRestricted=true` adds `REGION_XX`,
      `restricted`, with `region_xx_yearly` and 21 grace days. Its archive is the one exported
      before the release: the product needed no re-export. The OpenAPI document lists the
      parameter and both product schemas.

### Outside njord, against staging

MX Mariner's work, tested against `staging-njord.mxmariner.com`
([Work outside njord](#work-outside-njord), `restricted_charts.md` §15).

- [ ] The key issuer holds `regionKeyMaster`, derives archive keys, and gives a key for a
      licensed region's archive only to a purchase of one of the products the manifest lists
      for that region.
- [ ] The key issuer mints tokens with one of `chartAccessJwtSecrets`.
- [ ] The apps open `MXT1` archives with the shared test vectors passing, and open the staging
      region's archive with the key the issuer derives for it. The first half is done: MX
      Mariner's decryptor opens every vector (2026-12-03). Nothing in the apps calls it yet.
- [ ] `mxmariner.com/app` reaches njord through a proxy on its own origin.

### Production, last

Nothing here starts until every box above is ticked
([Production is last](#production-is-last)).

- [ ] Production's configuration holds `"unRestrictedProducers": [550]`.
- [ ] Every production chart still carries `DSID_AGEN` as the integer 550 (7,266 of 7,266 on
      2026-11-24).
- [ ] No ingest is running in production.
- [ ] `cargo xtask --env production --execute promote`.
- [ ] Production serves its NOAA charts as before: `GET /v1/chart?name=` reports
      `restricted: false`, an anonymous tile still draws the chart, a region archive still
      installs in the app, and all three rows of
      [What the release changes](#what-the-release-changes-for-the-charts-there-today) hold.
- [ ] `regionKeyMaster` and `chartAccessJwtSecrets` are delivered to production
      (`cargo xtask --env production secrets`) and held by the key issuer for production.
- [ ] Production's licensed region is defined and its first restricted cell ingested, and the
      checks of [The first restricted cell, in staging](#the-first-restricted-cell-in-staging)
      hold in production.
