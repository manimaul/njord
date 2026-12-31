# Automatic routes

`POST /v1/route` finds routes between two positions for a vessel: up to three clearly different
ones, for example either side of an island, that keep to water deep enough and clear of
hazards where there is any. Where there is not, it does what it can and says how much of the route is
doubtful. The route is a draft for the navigator to check. It knows nothing of tide
height, weather or traffic.

The plan it was built from, with the parts that belong to mxmariner.com's backend, the web and the
apps, is `docs/explorations_unimplemented/explore_auto_route_service.md` in the mxmariner
repository.

**Status (2026-12-31):** built, and measured on NOAA's Washington charts against six routes of a
navigator. It is not deployed, and the grid is off in both environments. The values marked *judgment*
below are the search's own.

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
better for level 14, 1:50,000 for 13, and so on. Each cell has nine values of a byte each: the
shallowest and the deepest its water may be, both again for the best way through it, the least depth of
a hazard near it, the distance to land, the overhead clearance, the areas it lies in, and the distance to the edge of
its channel.

- **It holds what is charted, not verdicts,** so one grid serves every draft and height.
- **The most detailed chart wins** in each cell, as in Njord's tiles.
- **Rounding goes to the safe side.** A cell on the border of two depth areas has the shallower
  depth. Land, structures and areas closed to entry fill every cell they touch.
- **The scale at which a display hides an object plays no part.** A rock that is not drawn is there.
- **Restricted charts are left out** (`docs/CHART_ACCESS_CONTROL.md`), and the places only they cover
  count as uncharted.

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
   is remembered, and the coarse search is run again without it. One that leads only through a last
   resort is remembered with its cost, and the coarse search looks for something better. Routes of up to 60 nautical miles
   use level 14 throughout. The middle of longer ones uses coarser levels, which are never deeper
   than the finer ones they summarize.
4. **Straightening** replaces the path with few legs. Every leg is checked, cell by cell, against
   the same costs as the path.
5. **Other ways:** water near the ways found is made more expensive and the search is repeated. A
   way counts as different when land or shoal lies between it and the others.

### The rules

**Only a chart closes a way, never the lack of one.** What is certainly too shallow on a large scale
chart is closed. Water that may be too shallow, water without a charted depth, and a place closer to
land or to a hazard than one would like are a *last resort*: they cost 10 times as much and more, so a
route uses them only where there is nothing better near, and the answer says for how far.

| Rule | Value |
|---|---|
| Depth needed | the draft plus 20% of it, at least 0.5 m more (*judgment*); 5 m without a draft |
| Too shallow for certain | blocked: the *deep* end of the charted range is less than the depth needed, on a chart of 1:50,000 or larger (*judgment*) |
| May be too shallow | last resort: only the shallow end is, or the chart is of a smaller scale |
| No charted depth, unsurveyed, no chart at all | last resort |
| Water below twice the depth needed | up to 3 times the cost (*judgment*) |
| Land, structures | blocked; within 25 m of them last resort |
| Within 100 m of land or shoal | up to 3 times the cost, outside channels (*judgment*) |
| Rocks, wrecks, obstructions, floats | blocked where they are when shallower than the depth needed, or of unknown depth; within 40 m of them last resort (*judgment*) |
| Buoys, beacons, lights, piles, log storage areas | the same, within 15 m (*judgment*) |
| Oil and gas platforms | the same, within 200 m (*judgment*) |
| Bridges, overhead cables, pipes | blocked below the height plus 1 m (*judgment*). A bridge that opens counts as open. One charted without a clearance is a last resort, and the answer gives its clearance as 0. Without a height all are ignored, and the answer gives the lowest clearance |
| No entry | blocked |
| Traffic lanes, roundabouts, deep water routes, separation zones | 1.2 times the cost (*judgment*): crossed where that is shorter, and otherwise passed beside |
| Within 200 m outside a lane | 1/16 cheaper (*judgment*) |
| Areas to be avoided | twice the cost (*judgment*) |
| Restricted entry | 1.1 times the cost (*judgment*). NOAA charts all of Puget Sound and the San Juan Islands so |
| Channels and fairways | cheapest in the middle (*judgment*) |
| Other ways | at most 1.3 times the cost of the cheapest (*judgment*) |

A lock is passed as any other narrow water; nothing says that there is one. A depth is taken as
charted, whatever the survey's quality. The soundings inside a depth area are not read, so an area
charted from 1.8 to 5.4 m stays doubtful even where its soundings are deeper.

## The service

`POST /v1/route` takes the admin signature, as Njord's other signed routes do. Without one the answer
is an empty 401. The body and the answer are `RouteRequest` and `RouteResponse` in `njord-model`:

```json
{"start": {"latitude": 47.6815, "longitude": -122.4125},
 "end": {"latitude": 48.1085, "longitude": -122.7505},
 "draft": 1.8, "height": 17.0}
```

Draft and height are in meters and optional. Each route of the answer has its points, its length, its
cost against the cheapest, the least charted depth and clearance, and three lengths in meters:

| | |
|---|---|
| `laneMeters` | in traffic lanes and separation zones |
| `doubtfulMeters` | where the water may be too shallow, or a hazard is close. **A client should show it** |
| `unchartedMeters` | where no chart gives a depth. **A client should show it** |

A refusal is `{"error": "<code>"}`:

| Status | Codes |
|---|---|
| 400 | `invalidRequest` |
| 422 | `tooFar` (500 nautical miles, or across the antimeridian), `startNotNavigable`, `endNotNavigable`, `noRoute`, `tooComplex` |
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
| Grid size | 43 MB in 351 files |
| Full build | 55 to 60 s |
| Search, 17 trips of 1 to 140 nautical miles | 0.03 s to 4 s, the deadline |
| Memory of a search | 41 MB at most |

The longest trips spend the end of their time on other ways, so a slower machine gives fewer routes
before it gives none. The full US catalog has not been built.

Six routes a navigator had made, of 10 to 59 nautical miles between Olympia and the San Juan Islands,
were searched again from their first to their last point, with a draft of 1.8 m (theirs is not known):

| Route | Theirs | Closest found | Farthest apart | Shortest found |
|---|---|---|---|---|
| Sucia Island | 20.6 nm | 20.6 nm | 130 m | 20.6 nm |
| McMicken Island | 10.3 nm | 9.9 nm | 440 m | 9.9 nm |
| Blake Island, west | 19.8 nm | 18.9 nm | 900 m | 18.9 nm |
| Shilshole | 27.6 nm | 26.4 nm | 2.3 km | 26.4 nm |
| Blake Island, East Sound | 19.6 nm | 18.8 nm | 2.7 km | 17.6 nm, by Colvos Passage |
| Port Townsend | 59.3 nm | 58.5 nm | 3.1 km | 56.4 nm |

No part of theirs lies where the search would not go, and only a few meters lie in a last resort. They settled that lanes, separation zones and regulated areas cost little, and that
floats and log storage areas are passed close by.

### The benchmark

```bash
cargo run --release -p njord-server --example build_routing_grid -- crates/njord-server/resources
cargo run --release -p njord-router --example route_bench -- \
    <chartTempData>/routing crates/njord-router/benchmark/puget_sound.json --geojson /tmp/routes.geojson
```

It prints distance, legs, distance in lanes and zones, how much lies where the vessel must not go, in
doubtful and in uncharted water, and the least depth, for each route and for the rules of the apps' own
search as the baseline. `--check` makes going where the vessel must not, a missing route or a 95th
percentile of 5 seconds a failure. The trips in `puget_sound.json` are stand-ins with only a start and an end. A reference route with all its points
is also compared with: `off` is how far the found route is from it at most. The navigator's six are not
in the repository.

## Open

- **The middle of a channel, or slightly to starboard** (Rule 9)? Now it is the middle.
- **What 1:50,000 decides.** A depth area on a smaller scale never closes a way, not even one that
  dries. Land does on every scale.
- **The Olympic coast's area to be avoided** is meant for large ships, and every vessel is kept out of
  most of it, at the price of about 25 nautical miles from Westport to Neah Bay.
