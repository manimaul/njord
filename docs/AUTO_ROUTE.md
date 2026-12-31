# Automatic routes

`POST /v1/route` finds routes between two positions for a vessel: up to three clearly different
ones, for example either side of an island, that stay in water deep enough, clear of hazards, and
out of traffic lanes. The route is a draft for the navigator to check. It knows nothing of tide
height, weather or traffic.

The plan it was built from, with the parts that belong to mxmariner.com's backend, the web and the
apps, is `docs/explorations_unimplemented/explore_auto_route_service.md` in the mxmariner
repository.

**Status (2026-12-31):** built, and measured on NOAA's Washington charts. It is not deployed, and
the grid is off in both environments. The values marked *judgment* below have not been reviewed
against reference routes from a navigator, which is the next step.

## The parts

| Part | Where |
|---|---|
| The routing grid is drawn from the charts | `njord-router`'s `raster`, run by `njord-ingest` (`njord-server`'s `routing_grid`) |
| The grid's files | `<chartTempData>/routing`, format in `njord-router`'s `pack` |
| The search | `njord-router`'s `cost`, `astar` and `search` |
| The service | the `njord-router` binary: `service`, `config` |

`njord-router` reads the grid's files and nothing else. It has no database connection.

## The routing grid

A pyramid of Web Mercator tiles of 256 × 256 cells, from level 8 (cells of 611 m at the equator) to
14 (9.6 m; 6.5 m at 47° N). A level exists only where a chart is detailed enough for it: 1:25,000 or
better for level 14, 1:50,000 for 13, and so on. Each cell has seven values of a byte each: the
shallowest charted depth, the depth of the best way through it, the least depth of a hazard near it,
the distance to land, the overhead clearance, the areas it lies in, and the distance to the edge of
its channel.

- **It holds what is charted, not verdicts,** so one grid serves every draft and height.
- **The most detailed chart wins** in each cell, as in Njord's tiles.
- **Rounding goes to the safe side.** A cell on the border of two depth areas has the shallower
  depth. Land, structures, separation zones and areas closed to entry fill every cell they touch.
- **The scale at which a display hides an object plays no part.** A rock that is not drawn is there.
- **Restricted charts are left out** (`docs/CHART_ACCESS_CONTROL.md`), and the places only they cover
  are uncharted.

`enableRoutingGrid` turns the builder on, in the process that runs the ingest workers. After a
change it draws again only the files the changed charts touch, and it waits while an ingest or a
region export runs. `state.json` beside the files says which charts the grid was drawn from and what
is still to do, so a build that was interrupted goes on. Raise `GRID_VERSION` in `routing_grid.rs`
with any change to the rules or the format: everything is then drawn again.

The router looks for a new `generation` every 30 seconds. The first build announces itself only when
it is complete.

## The search

1. **The ends** are moved to usable water up to 250 m away. It must be connected to more water than
   a pool behind a breakwater.
2. **The coarse grid** gives a way. There a cell is open when the vessel can get through somewhere
   in it, so a channel narrower than a cell is not lost.
3. **The fine grid** proves the way in a corridor around it. A corridor that turns out to be closed
   is remembered, and the coarse search is run again without it. Routes of up to 60 nautical miles
   use level 14 throughout. The middle of longer ones uses coarser levels, which are never deeper
   than the finer ones they summarize.
4. **Straightening** replaces the path with few legs. Every leg is checked, cell by cell, against
   the same costs as the path.
5. **Other ways:** water near the ways found is made more expensive and the search is repeated. A
   way counts as different when land or shoal lies between it and the others.

### The rules

| Rule | Value |
|---|---|
| Least depth | the draft plus 20% of it, at least 0.5 m more (*judgment*); 5 m without a draft |
| Water below twice the least depth | up to 3 times the cost (*judgment*) |
| Land | blocked within 25 m |
| Within 100 m of land or shoal | up to 3 times the cost, outside channels (*judgment*) |
| Rocks, wrecks, obstructions | blocked within 40 m when shallower than the least depth, or of unknown depth (*judgment*) |
| Buoys, beacons, lights, piles | blocked within 15 m (*judgment*) |
| Offshore platforms | blocked within 200 m (*judgment*) |
| Bridges, overhead cables, pipes | blocked below the height plus 1 m (*judgment*). A bridge that opens counts as open. One charted without a clearance is blocked. Without a height all are ignored, and the answer gives the lowest clearance |
| Separation zones, no entry | blocked |
| Traffic lanes, roundabouts, deep water routes | 3 times the cost (*judgment*) |
| Within 200 m outside a lane | 1/16 cheaper (*judgment*) |
| Restricted entry, areas to be avoided | twice the cost (*judgment*) |
| Channels and fairways | cheapest in the middle (*judgment*) |
| Other ways | at most 1.3 times the cost of the cheapest (*judgment*) |

Locks are not known to the search. Nor is a depth area's quality: a depth is taken as charted.

## The service

`POST /v1/route` takes the admin signature, as Njord's other signed routes do. Without one the answer
is an empty 401. The body and the answer are `RouteRequest` and `RouteResponse` in `njord-model`:

```json
{"start": {"latitude": 47.6815, "longitude": -122.4125},
 "end": {"latitude": 48.1085, "longitude": -122.7505},
 "draft": 1.8, "height": 17.0}
```

Draft and height are in meters and optional. A refusal is `{"error": "<code>"}`:

| Status | Codes |
|---|---|
| 400 | `invalidRequest` |
| 422 | `tooFar` (500 nautical miles, or across the antimeridian), `uncharted`, `startNotNavigable`, `endNotNavigable`, `noRoute`, `tooComplex` |
| 503 | `busy` with `Retry-After`, `unavailable` (no grid) |
| 504 | `timeout` |

How often somebody may ask is the caller's to limit. The router limits only what it does at once, by
the `router` object of the configuration:

| Key | Default | Meaning |
|---|---|---|
| `port` | 9001 | Listen port; `host` is shared with `njord-server` |
| `searches` | 2 | Searches at once. Each takes a processor |
| `queue`, `queueMillis` | 4, 800 | How many more wait, and how long, before `busy` |
| `searchMillis` | 4000 | The deadline of a search. The routes found by then are the answer |
| `searchMemoryMb` | 64 | The most memory of one search |
| `cacheMb` | 64 | The grid tiles kept between searches |

`GET /metrics` has the outcomes, the search times, the peak memory of a search and the cache in the
Prometheus text format. `GET /healthz` answers while the process runs. The Ingress routes neither.

**Positions are never logged.** There is no request log, and nothing kept between requests is about
one: the cache holds chart data.

`/v1/route` is not in `njord-server`'s OpenAPI document, which lists that server's routes.

## Measurements

NOAA's Washington charts (305 cells), on a developer's machine, 2026-12-31. Production's processors
are slower, by how much is not measured.

| | |
|---|---|
| Grid size | 30 MB in 351 files |
| Full build | 50 s, 56 MB of memory at most, beside PostgreSQL |
| Search, 16 trips of 1 to 140 nautical miles | 0.03 s to 3.7 s |
| The service with two of the longest searches at once | 171 MB, both answered in 3.8 s |
| Memory of a search | 33 MB at most |

The longest trips spend 1 to 2 seconds on the first route and the rest on others, so a slower
machine gives fewer routes before it gives none. The full US catalog has not been built.

### The benchmark

```bash
cargo run --release -p njord-server --example build_routing_grid -- crates/njord-server/resources
cargo run --release -p njord-router --example route_bench -- \
    <chartTempData>/routing crates/njord-router/benchmark/puget_sound.json --geojson /tmp/routes.geojson
```

It prints distance, legs, distance in lanes and zones, the least depth and whether a hazard is
crossed, for each route and for the rules of the apps' own search as the baseline. `--check` makes a
crossed hazard, a missing route or a 95th percentile of 5 seconds a failure. The trips in
`puget_sound.json` are stand-ins with only a start and an end. A reference route with all its points
is also compared with: `off` is how far the found route is from it at most.

## For review

- **Traffic lanes in narrow water.** From Elliott Bay to Eagle Harbor the search goes 8.3 nautical
  miles, by way of a precautionary area, where straight across is 6.7. The cost of the lane does this: with
  the separation zone open the route is as long. A navigator, and the ferry, cross directly.
- **Separation zones are blocked,** as planned. Rule 10(e) of the COLREGS lets a crossing vessel enter
  one.
- **The entrance of Gig Harbor** is charted too shallow for a draft of 1.8 m and its margin at datum,
  so there is no route. The tide is not considered.
- **The middle of a channel, or slightly to starboard** (Rule 9)? Now it is the middle.
