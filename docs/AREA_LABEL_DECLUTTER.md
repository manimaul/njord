# Decluttering Area Labels

_Date: 2026-12-31 · Code: branch `s52_and_declutter` at `9e99927f` · Scope: every text that the style draws on areas and lines, and why the same name
shows several times. Continues §4.2 of [`SYMBOL_PLACEMENT_AUDIT.md`](SYMBOL_PLACEMENT_AUDIT.md)._

## 1. Conclusion

- **The tile cut causes most copies.** MapLibre labels every piece of an area in every tile. In the Puget Sound 87% (sea) and 89% (land) of the
  extra copies come from that, and 7% from chart edges.
- **It is common.** On a 1280 × 800 screen a land name shows 2.3 times on average (up to 15), a sea name 1.3 times (up to 12).
- **Names are also missing.** More than half of the names with room on the screen are not shown at all, mostly because soundings,
  lights and dangers, which are placed first, take their place. At exactly zoom 13 and 14 "Port Madison" does not show at all.
- **So one point per name is not enough.** Placed where the labels are now, it removes the repeats, but the names of large sea areas
  then show in 14% of the cases instead of 54%. The rule in §3 has three parts that belong together: one place per name, names that go
  around each other, and roomy names above the deep soundings.
- **Expected result, from a prototype:** 1.02 copies per name on a screen, about as many labels as now, but more different names.
- **The price:** of a very large island or sea, a screen can show no name. On a phone that is so in more than half of the cases (§5).
  Some small names that show now are hidden too (§4).

## 2. Findings by priority

| Priority | Class and text | Repetition | Needs |
|---|---|---|---|
| **High** | `SEAARE` name | Fault. Also 56 px right and 28 px down of its place | The rule of §3 |
| **High** | `LNDARE`, `LNDRGN` name | Fault. The two classes can carry the same name (32 cases of one chart) | The rule, as one family |
| **Medium** | `BRIDGE` name | Fault. Each span has the name: up to 9 areas of one bridge in a chart, 5 copies on a screen | One name per bridge: §3 steps 1 to 3, on the label point of the audit's §4.2 |
| **Medium** | `ACHARE` name | Fault. Up to 5 copies along one outline | One name, with its sign (audit §4.1) |
| **Medium** | `PILBOP` name | Fault. Up to 8 copies on a screen, by tile | One name, with its sign (audit §4.1) |
| **Low** | `TUNNEL` name | Fault, by tile: "Baytown Tunnel" is one area and shows 2 times at zoom 15 and 3 at zoom 16. Rare: 2 of 10 tunnels have a name | One label per object (§3, existing code) |
| **None** | Clearances of `BRIDGE`, `CBLOHD`, `PIPOHD`, `CONVYR`, `GATCON`, `CRANES` | Wanted between objects: each span or cable has its own, even if equal. A copy per tile is a fault | A label point per object, never one per value |
| **None** | `SBDARE` letters | Harmless. 90% or more of the repeats are different areas with the same letter | Nothing |
| **None** | Depths of `OBSTRN`, `WRECKS` | Wanted: a danger must keep its depth | Nothing; never hide |
| **None** | Bearings of `NAVLNE`, `RECTRC`, `RCRTCL`, `DWRTCL`, `RADLNE`; `RDOCAL` | Wanted along a line | Nothing |
| **None** | `OFSPLF`, `TIDEWY`, `BERTHS` name, `TSSLPT` note | No repeat seen; few objects | Nothing. `BERTHS` labels points twice in the style, and collision hides the second |

`FSHGRD` has a symbol and no text. `BUAARE`, `ACHBRT`, `FAIRWY`, `DOCARE`, `LAKARE`, `RIVERS` and `CANALS` have names but njord draws none.
If `BUAARE` gets one (S-52 text group 26), it belongs to the land family.

## 3. The rule

For `SEAARE`, `LNDARE` and `LNDRGN`, in the tile encoder. Distances are screen pixels at the tile's own zoom: a tile is 512 px, or 4,096
units. "Room" is the distance from a place to the nearest limit of the visible area.

1. **The same name.** The key is the family (sea: `SEAARE`; land: `LNDARE` and `LNDRGN`), `validity::key`, and `OBJNAM` in lower case with
   letters and digits only. The chart, its scale and the `LNAM` do not count. No fuzzy matching: "North Pender" and "South Pender Island" are
   two letters apart.
2. **What is seen.** Take the areas and points with that name in the tile grown by **1,280 px** (2.5 tiles) on each side, from the charts
   drawn at this zoom. Cut them as `add_signs` does, larger scales first. Only names that are in the tile itself are needed. Lines have no name today and get none.
3. **One thing.** Pieces less than **256 px** apart are one thing. This joins the pieces on two charts, on charts of different scale, of two
   classes, and a point with its area. Things farther apart are different places and each has its name.
4. **A thing up to 1,024 px wide and high has one label,** at its roomiest place (the pole of inaccessibility of the joined
   areas, not cut by the tile). For points only, it is the point. The tile that holds the place holds the label.
5. **A larger thing repeats its name.** Each tile proposes one place: the one with the most room, where 128 px or more count as equal,
   and among equals the nearest to the tile's middle. Tiles are ranked by room in steps of 16 px, then by position (column and row both even first, then
   both odd, then the rest), then by coordinates.
   - Round 1: a place stays if it beats those of all eight tiles around it.
   - Round 2: among the tiles that have no winner in or next to them, and at least 32 px of room, the same again.

   Whether a tile wins depends on the two rings of tiles around it, which step 2 covers.
6. **Go around the other names.** After that, the tile moves its own labels apart, those with the least room choosing first. A label moves to the best
   place in this tile whose estimated box is free, but not to one with less than half its room. It stays when there is none. Moving changes no decision, so
   neighbors need not know.
   The signs of the tile (`SIGN`) should count as taken: they also go to the roomiest place, and then hide the name. This part is not in the prototype.
7. **The tile.** The label is a point in a new tile layer, for example `NAMES`, with the props of the object it is in, its class, and
   its room (`_RM`, 0 to 128). The areas and points in the class's own layer get a marker prop such as `_NP`.
8. **The style.** The three class label layers keep their look but draw only what has no `_NP`. For `NAMES`:
   - The text is centered on the place, without the offset of `SEAARE`. `text-variable-anchor` is center, top, bottom, left, right with a radial offset of 0.6.
   - `symbol-sort-key` is minus the room, so that of two names that collide the smaller one goes.
   - Names with 16 px of room or more go directly above `SOUNDG_*_deep` and `SOUNDG_*_medium`, which move below them. Smaller names stay below those
     soundings. Both stay below buoys, lights, dangers and shallow soundings.

**On the existing code.** The working tree for the audit's §4.2 already has a tile layer `LABEL` (`njord-geo/src/label.rs`, `njord-server/src/labels.rs`).

- _Use as it is:_ the layer `LABEL` for `NAMES`, `_PT` for `_NP`, `_TN` and `_CL`, `visible` for the cut of step 2, and `groups` with a `Gap` of 0 m and 256 px for step 3.
  Only `_RM` is new.
- _Do not add the three classes to `label::CLASSES`._ That reads each object whole and follows all that share its name. "Salish Sea" at zoom 14 is 338 areas of 162 charts
  with 306,000 vertices, for each tile it touches. They need a query of their own with the fixed window of step 2, clipped to it, and with points, which
  `find_whole_features` leaves out.
- _Do not use `label_places`._ Its spacing starts at the middle of the whole object, which the window does not show. Its middle is also the center of the outline, or
  a place half way across from the edge nearest to that, and not the roomiest place. Steps 4 and 5 replace it.
- _`TUNNEL`_ does fit `label::CLASSES`, as a `Label::Name`. Its text is the prop `_name` (`NOBJNM` before `OBJNAM`), so that is what to share and draw. Its own area and
  line texts then need `unplaced`.

**Never lose the only copy.** Every thing up to 1,024 px has a label by itself, and of a larger one the best place always wins round 1. A client can still
hide it by collision, as now, and then there is no second copy to show instead.

**When zooming,** a small thing keeps its place, because that does not depend on the tile. Its place moves only when a chart of another scale takes over. The
labels of a large thing move at each whole zoom.

**A larger-scale chart over part of an area** changes nothing: both charts' pieces are one thing. Remainders of a covered area are rare (under 10% of the
area left in 4 or 5 of about 1,000 things per zoom), so they need no rule.

**Region archives** end at the chart's zoom and are stretched. For them, the places of step 5 that lost, with 32 px of room or more, should be
in the tile too, shown from one zoom later like `_SZ` in `sign.rs`. They are then as dense as today's labels. Not in the prototype.

## 4. Expected numbers

480 random screens (Puget Sound and San Juans; zooms 9 to 16), drawn with the MapLibre copy of the web UI. The table compares the 360 of zooms 10
to 15 with the same screens drawn with the prototype. "Shown" is the share of names with at least 50 × 50 px on the screen that have a label there.

| Zoom | Sea: copies per name | Sea: names shown | Land: copies per name | Land: names shown | Labels per screen |
|---|---|---|---|---|---|
| 10 | 1.13 → 1.00 | 31% → 44% | 2.25 → 1.02 | 32% → 59% | 20.7 → 25.5 |
| 11 | 1.24 → 1.01 | 40% → 64% | 2.21 → 1.02 | 53% → 68% | 16.2 → 21.6 |
| 12 | 1.42 → 1.01 | 32% → 52% | 2.31 → 1.03 | 64% → 57% | 7.6 → 7.3 |
| 13 | 1.68 → 1.06 | 34% → 58% | 2.03 → 1.01 | 65% → 66% | 5.0 → 4.6 |
| 14 | 2.04 → 1.19 | 54% → 62% | 3.35 → 1.12 | 86% → 69% | 4.4 → 2.3 |
| 15 | 2.71 → 1.12 | 61% → 71% | 3.60 → 1.20 | 88% → 88% | 2.8 → 1.2 |
| All | 1.33 → 1.02 | 36% → 54% | 2.31 → 1.02 | 47% → 62% | 9.4 → 10.4 |

- **Screens with a repeated name:** sea 49% → 9%, land 58% → 11%.
- **Which names:** counted per screen and for names of every size, 2,324 show that do not now, and 1,331 show in both. 687 show now and not with the rule: half of them are
  hidden by something else, mostly at zoom 10, and half have their place off the screen.
- **Spacing** of the copies of a large name: 900 to 1,000 px in the median, seldom under 600.
- **Soundings:** no shallow one is lost. Of the others 11% go (23% at zoom 10, 4% at zoom 14).
- **Elsewhere** (all names above the deep soundings, an earlier form of step 8): New York, land 3.6 → 1.05 and sea 2.3 → 1.06 copies; Louisiana,
  3.1 → 1.05 and 1.9 → 1.05. Fewer names show there than now: in New York 78% → 61% of the land names
  and 45% → 41% of the sea names, in Louisiana 61% → 49% of the sea names (land 72% → 74%).

**Where the extra copies come from** (share of the copies beyond the first, zooms 9 to 16):

| Mechanism | Puget Sound, sea | Puget Sound, land | New York, land |
|---|---:|---:|---:|
| The same object in several tiles | 69% | 66% | 54% |
| Several pieces of it in one tile | 18% | 23% | 9% |
| Neighboring charts of one scale | 7% | 7% | 6% |
| Charts of different scale | 3% | 3% | 7% |
| Several objects of one chart | 3% | 1% | 22% |
| `LNDARE` and `LNDRGN` | – | 0% | 3% |

A point and an area with the same name in one chart are rare: 31 of some 13,900 names.

**The two reported cases:**

- **Blakely Island** is one `LNDARE` area per chart, so its copies are tile cuts. At zoom 12 the chart is `US4WA1JI`
  (`0226C8473C64A2D0`), in tiles 651/1414, 650/1414 and 650/1413. At zoom 14 it is `US5WA1HN` (`0226FA0A9DBBA1ED`). `US4WA1JI` and `US5WA1HO` spell it "Blakeley", which stays a second
  name where they meet. Eleven names of this region differ like that, by a letter or two.
- **Port Madison** is one `SEAARE` area at zoom 14 in `US5SEAHJ` (`0226AB09D3EBA1ED`), in tiles 2615 to 2617 / 5712 to 5714. Around it are five
  small areas of the same name in the neighboring charts (`US5SEAGJ`, `HI`, `HK`), and at zoom 12 there are three in `US4WA1HJ` and `US4WA1GJ`. A `BUAARE` point has the name too, but is not drawn.

## 5. Notes

**What S-52 says** (Presentation Library 4.0, Part I). An area's text sits at its center, or close enough to show which area it is for, and an area that the display splits has one in each part
(§8.5.1). The name of `SEAARE`, `LNDRGN` and `LNDARE` is centered (Appendix B). Text is drawn above everything else (§9.1), so no sounding hides
a name. Geographic names are "Other text", which a mariner may turn off (§14.4). Step 5 departs from "in each displayed part", because a tile server does not know the display.

**The choice that is open: how often a large name repeats.** The table gives, for names with at least 60,000 px² on the screen, before collisions,
zooms 11 to 14:

| Option | Has a place, 1280 × 800 | Repeated there | Has a place, 412 × 800 |
|---|---:|---:|---:|
| Every tile, as now ¹ | 98% | 89% | 89% |
| At least 512 px apart | 75% | 22% | 56% |
| **Step 5** | **70%** | **6%** | **42%** |
| Step 5 without round 2 ¹ | 55% | 3% | 32% |

¹ Zooms 10 to 13.

After collisions, large land names show on 46% of the phone screens (88% now) and large sea names on 41% (34% now). If that is too few, 512 px is the
alternative. It needs only the 3 × 3 tiles that signs read.

**Simpler options, and why not:**

- _A style change only_ (`text-padding`, sort keys): MapLibre has no rule against the same text twice, and padding hides other names.
- _One point per object, made at ingest_: it is cheap, but leaves the chart edges, and a large sea has its only name far away. The point can also lie under a
  larger-scale chart.
- _The sign rule as it is_: "only where it fits" drops the names of most small islands.
- _One point, drawn where the labels are now_: loses the sea names (§1).

**Compatibility.** Released apps ignore `NAMES` and draw the class layers as before, repeats included. A new style with an old archive finds no `_NP` and also draws as
before.

**Cost.** The added query is the main part. For the 5 × 5 tiles it took 28 to 70 ms on a busy machine, where whole tiles took 140 to 280 ms, so
about a fifth to a quarter. It costs only 1.1 to 1.4 times as much as 3 × 3 tiles. To keep it low: use `geom && box` instead of `st_intersects`
(15 to 30% faster), and run it beside the sign query or join the two. The time of the geometry was not measured in Rust.

## 6. Test places

`name,zoom,lon,lat`, for a 1280 × 800 screen. "Labels / names" are those of the three classes that are shown.

| Place | Case | Now | Expected |
|---|---|---|---|
| `blakely12,12.03,-122.80,48.56` | The first report; also Lopez and Cypress Island | 11 / 5, Blakeley 3× | 15 / 14, one each; Rosario Strait 2× |
| `blakely13,13,-122.80,48.56` | An island that just fits | Blakeley 4× | 1× |
| `blakely14,14,-122.80,48.56` | Larger than the screen | Blakely 7×, Blakeley 2× | 2× and 1× or none |
| `madison13,13.4,-122.515,47.73` | The second report; three seas on top of each other | No Port Madison | Port Madison, Puget Sound, Salish Sea, 1× each |
| `madison14,14.17,-122.52,47.733` | The hard case: a bay of 1,900 px | 1 label | Port Madison 3×, all near the edge of the screen |
| `spelling14,14,-122.775,48.56` | Chart edge with two spellings | Blakely 4×, Blakeley 2× | 3 / 3 |
| `whidbey12,12,-122.60,48.20` | Long islands and a channel | Whidbey 4×, Camano 3× | 10 / 10 |
| `orcas13,13,-122.90,48.64` | A concave island | Orcas 6× | 8 / 8 |
| `sanjuan11,11,-123.00,48.55` | Crowded; soundings must stay | 29 / 26 | 68 / 67 |
| `mcarthur11,11,-122.88,48.375` | "Mc Arthur" and "McArthur Bank" side by side | 1× | 1×; the zoom 11 test is that it stays one name |
| `bluff13,13,-122.66,48.246` | A point beside an area of the same name | No Blowers Bluff; Whidbey 4× | Blowers Bluff 1×; 7 / 7 |
| `mudbay12,12,-122.841,48.454` | Mud Bay; its namesakes 8,000 px away keep theirs (`-122.897,48.751`) | Mud Bay 1×, Lopez 5× | Mud Bay 1×, if step 6 avoids signs. In the prototype a sign and dangers hide it |
| `tunnel15,15,-95.0146,29.7072` | A small area across a tile edge | Baytown Tunnel 2× | 1× |
| `tunnel16,16,-95.0146,29.7072` | The same, in more tiles | Baytown Tunnel 3× | 1× |
| `elliott14,14,-122.37,47.60` | Anchorages inside a bay inside two seas | 3 / 2 | 7 / 5 |

**Neighboring tiles** are best checked by decoding: over a block of tiles, no name may have two points closer than 512 px, except where step 6 or two
separate things bring them closer (4 to 6 of thousands in the prototype).

## 7. Method and limits

- **Measured:** the counts of §2 and §4 are of labels that MapLibre placed, read from its placement and joined with the decoded tiles, not only of what is in
  the tiles. The screens are at whole zooms and 1 px per pixel. The data are the 337 charts of the QA database. The clearances and the other classes of §2 come
  from 231 screens around 77 objects and from the screens above.
- **Prototype:** steps 1 to 6 in Python, over whole regions at once, with the points drawn over the server's tiles. It has no validity key, marker or late
  labels, and tile agreement follows from the rule but was not tested on separately cut tiles.
- **Inferred:** how the rule fits the existing code (read, not tried), the cost on an idle machine, the behavior of the native apps, and the effect on region archives.
- The rule makes more small names visible at zooms 10 and 11. Whether that is too many is a matter of taste. The 16 px of step 8 is the setting for it.
