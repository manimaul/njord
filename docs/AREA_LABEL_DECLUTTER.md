# Decluttering Area Labels

_Date: 2026-12-31 · Code: before decision D38, at `9e99927f` · Scope: every text that the style draws on areas and lines, and why the same name
shows several times. Continues §4.2 of [`SYMBOL_PLACEMENT_AUDIT.md`](SYMBOL_PLACEMENT_AUDIT.md)._

_Built 2026-12-31: `njord-geo/src/names.rs` (the places), `njord-server/src/area_names.rs` (reading), `njord-symbology/src/layers/area_name.rs`
(names and style layers), `Db::find_named_features`. §3 describes what is built; §4 has the prototype's numbers and those of the built rule._

## 1. Conclusion

- **The tile cut causes most copies.** MapLibre labels every piece of an area in every tile. In the Puget Sound 87% (sea) and 89% (land) of the
  extra copies come from that, and 7% from chart edges.
- **It is common.** On a 1280 × 800 screen a land name shows 2.3 times on average (up to 15), a sea name 1.3 times (up to 12).
- **Names are also missing.** More than half of the names with room on the screen are not shown at all, mostly because soundings,
  lights and dangers, which are placed first, take their place. At exactly zoom 13 and 14 "Port Madison" does not show at all.
- **So one point per name is not enough.** Placed where the labels are now, it removes the repeats, but the names of large sea areas
  then show in 14% of the cases instead of 54%. The rule in §3 has three parts that belong together: one place per name, names that go
  around each other, and roomy names above the deep soundings.
- **Result:** 1.02 copies per name on a desktop screen (1.76 before) and 1.00 on a phone (1.43). Screens with a repeated name go from 87% to 12%, on a
  phone from 52% to 0%.
- **The price:** of a very large island or sea, a screen can show no name. Of the names with at least 60,000 px² on a random screen, 58% show on a
  desktop (69% before) and 30% on a phone (63% before). How often a name repeats is one constant (§5).
- **Soundings:** no medium or shallow sounding is hidden by a name. The deep ones lose 5% (§4).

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
units. "Room" is the distance from a place to the nearest limit of the visible thing, at most 128 px. `REPEAT` is the constant in `names.rs`, 1,024 px.

Everything is decided on squares of the whole map, not on shapes cut by a tile: a square of 16 px is in an area or not, whichever tile asks. That is what makes
tiles that are cut separately agree, and it costs less than joining the shapes.

1. **The same name.** The key is the family (sea: `SEAARE`; land: `LNDARE` and `LNDRGN`), `validity::key`, and `OBJNAM` without ASCII spaces and
   punctuation, in lower case. Letters outside ASCII stay as they are, so that SQL and Rust compare alike. The chart, its scale and the `LNAM` do not
   count. No fuzzy matching: "North Pender" and "South Pender Island" are two letters apart.
2. **What is seen.** Take the areas and points with that name in the tile grown by **1,664 px** on each side (three squares of step 5 and the room around a
   place), from the charts drawn at this zoom that the viewer may see. A square belongs to the largest-scale chart that covers its middle. Charts that no square
   belongs to are not read. Only names that are in the tile itself are needed; a tile without names reads nothing. Lines get no name.
3. **One thing.** Pieces less than **256 px** apart are one thing. It is decided on squares of 64 px, so some pieces up to about 380 px apart are joined too. This joins
   the pieces on two charts, on charts of different scale, of two classes, and a point with its area. Things farther apart are different places and each has
   its name.
4. **A thing up to `REPEAT` wide and high has one label,** at its roomiest place, not cut by the tile. For points only, it is the point. The tile that holds the
   place holds the label.
5. **A larger thing repeats its name.** Each square of half of `REPEAT`, so 512 px, proposes one place: the one with the most room, and among equals the
   nearest to the middle of the square. The squares are ranked by room in steps of 16 px, then by position (column and row both even first, then both odd, then
   the rest), then by coordinates.
   - Round 1: a place stays if it beats those of all eight squares around it, unless a better one of round 1 is closer than 0.78 × `REPEAT` (799 px).
   - Round 2: among the squares that have no winner in or next to them, and at least 32 px of room, the same again, and not closer than that to a winner of
     round 1. Two places of round 2 can be closer: at least 512 px, 695 px in the tests.

   Whether a square wins depends on the **three** rings of squares around it, not two: on its neighbors, on the winners next to those, and on what these beat.
6. **Go around the other names, the signs and the dangers.** After that, the tile moves its own labels apart and off the signs (`SIGN`) it shows at its own zoom, those with the
   least room choosing first. A swept depth counts with the text below its bracket. A label moves to the best place in this tile whose estimated box is free, but
   not to one with less than half its room. It stays when there is none. Moving changes no decision, so neighbors need not know.
   The same goes for obstructions, wrecks, rocks, piles and dolphins, those around the tile included. A name that would still hide one keeps only the sides
   where it hides none (`_SD`, one or two sides). If there is none, it waits for a later zoom at which there is, and else is left out.
7. **The tile.** The label is a point in the tile layer `LABEL`, which the clearances and the names of bridges use too, with the props of the object it is in, its
   class (`_CL`), its room (`_RM`, 0 to 128), and the sides left to it by step 6 (`_SD`). The areas and points in the class's own layer get the marker `_PT`.
8. **The style.** The three class label layers keep their look but draw only what has no `_PT`. For the points:
   - The text is centered on the place, without the offset of `SEAARE`. `text-variable-anchor` is center, top, bottom, left, right with an offset of 0.6. A point
     has its name beside it.
   - `symbol-sort-key` is minus the room, so that of two names that collide the smaller one goes.
   - Names with **48 px** of room or more (`AREA_NAMES_ROOMY`) go above the **deep** soundings only (`SOUNDG_DEEP`, a layer of its own). All others (`AREA_NAMES`)
     stay below every sounding. All names stay below medium and shallow soundings, swept depths, buoys, lights, dangers and clearances, and above the texts of signs.
   - The symbols of dangers do not push a name away in the style. Placed before the names, they would come before the deep soundings too and hide 562 of 4,748. So
     step 6 does it, for a map with north up. On a turned map a name can lie over a danger's symbol, never over its depth.
9. **Late names for stretched tiles.** Region archives end at the chart's zoom and are stretched, two or three levels in practice. So a tile also has the names that
   the next three zooms would have, each with the zoom from which it is shown (`_SZ`, as the signs have). For each of those zooms the squares of step 5 are halved, and a place stays
   if it is then 799 px from all that are shown before. Small things get more names in this way too, because they are large on a stretched map. One late place per
   tile, as first planned, is too few after two or three levels. A late name is left out when step 6 moved it too close to an earlier one. It takes no
   room before its zoom: `text-ignore-placement` is a step by zoom, as its opacity is. MapLibre Native keeps the first value on a stretched tile, so there other texts
   can lie under a late name (read in its source, not tried).

**On the existing code.**

- The layer `LABEL` and the props `_PT`, `_CL` and `_SZ` are shared with the clearances. Only `_RM` and `_SD` are new.
- The three classes are not in `label::CLASSES`. That reads each object whole and follows all that share its name. "Salish Sea" at zoom 14 is 338 areas of 162 charts
  with 306,000 vertices, for each tile it touches. `Db::find_named_features` reads the window of step 2 instead, with the names in the tile, and points too.
- `visible`, `groups` and `label_places` are not used: the squares do their work. Clipping in SQL brought no gain and is not done.
- `TUNNEL` is in `label::CLASSES`, as a `Label::Name`. Its text is the prop `_name` (`NOBJNM` before `OBJNAM`). Its own area and line texts are `unplaced`.

**Never lose the only copy.** Every thing up to 1,024 px has a label by itself, and of a larger one the best place always wins round 1. Left out are only slivers of a
few square pixels at the edge of a larger-scale chart. A client can still hide a label by collision, as now, and then there is no second copy to show instead.

**When zooming,** a small thing keeps its place, because that does not depend on the tile. Its place moves only when a chart of another scale takes over. The
labels of a large thing move at each whole zoom.

**A larger-scale chart over part of an area** changes nothing: both charts' pieces are one thing. Remainders of a covered area are rare (under 10% of the
area left in 4 or 5 of about 1,000 things per zoom), so they need no rule.

## 4. Numbers

**The built rule**, against the server before it, with the MapLibre copy of the web UI: the places of §6 (13 screens) and 60 random screens (Puget Sound, New York,
Louisiana and others, zooms 10 to 15), each at desktop (1280 × 800) and phone size (412 × 800).

| | Random, desktop | Random, phone | §6, desktop | §6, phone |
|---|---|---|---|---|
| Labels per screen | 9.7 → 7.4 | 4.0 → 2.5 | 9.1 → 11.5 | 4.5 → 4.5 |
| Copies per name | 1.76 → 1.02 | 1.43 → 1.00 | 1.64 → 1.01 | 1.35 → 1.00 |
| Screens with a repeated name | 87% → 12% | 52% → 0% | 85% → 15% | 69% → 0% |
| Names with 50 × 50 px or more that show | 45% → 43% | 44% → 25% | 35% → 46% | 33% → 27% |
| Names with 60,000 px² or more that show | 69% → 58% | 63% → 30% | 46% → 67% | 41% → 32% |
| Deep soundings lost, net | 5% | 5% | 4% | 4% |

- **Worst loss of deep soundings** on one screen: 23% (7 of 31, zoom 10); in §6 14% (orcas13).
- **Medium and shallow soundings:** a name hides none. Six are missing on 60 desktop screens because clearances have moved, and 19 others show instead.
- **Agreement of tiles:** 15 blocks of 20 × 20 or 24 × 24 tiles at zooms 10 to 15. No name is doubled at a tile edge or chart border and none is off its area. The copies of a
  large name are 913 to 1,024 px apart in the median, at least 695 px, and at most 7% are under 800 px.
- **Stretched tiles:** zoom 12 tiles drawn at zooms 13, 14 and 15 show nearly the names of the real tiles, no name twice on 18 screens.

**Names and dangers.** Symbols that lie under a name within 5 px, on 192 desktop screens around objects of every class: before this rule, with steps 1 to 5
alone, and as built.

| | Before | Steps 1 to 5 | Built |
|---|---:|---:|---:|
| Rocks | 41 | 151 | 4 |
| Obstructions | 23 | 53 | 1 |
| Wrecks | 5 | 8 | 0 |
| Piles | 84 | 96 | 1 |
| Dolphins | 28 | 28 | 0 |
| Different names shown | 1,183 | 1,358 | 1,251 |

On a phone 479 names show there, against 537 before. The first table of this section is from before step 6 minded the dangers and was not measured again.

**The prototype,** drawn in Python on 480 random screens (Puget Sound and San Juans; zooms 9 to 16), with the MapLibre copy of the web UI. The table compares the 360 of zooms 10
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

**How often a large name repeats** was a choice: 1,024 px, accepted on 2026-12-31. It is the constant `REPEAT` in `njord-geo/src/names.rs`; 512, 768 and 1,024 are possible, and nothing else
changes with it. Measured after collisions, on the 60 random screens of §4:

| `REPEAT` | Copies apart, at least | Large names shown, desktop | Large names shown, phone | Screens with a repeat, desktop | The same, phone | Deep soundings lost, desktop / phone |
|---|---:|---:|---:|---:|---:|---:|
| Before | none | 69% | 63% | 87% | 52% | – |
| 512 | 399 px | 82% | 68% | 77% | 32% | 9% / 8% |
| 768 | 599 px | 68% | 38% | 43% | 2% | 7% / 7% |
| **1,024** | **799 px** | **58%** | **30%** | **12%** | **0%** | **5% / 5%** |

"Large" is 60,000 px² or more on the screen. "At least" holds where the rule sees both places; two that only fill a gap can be as close as half of `REPEAT`.

**Simpler options, and why not:**

- _A style change only_ (`text-padding`, sort keys): MapLibre has no rule against the same text twice, and padding hides other names.
- _One point per object, made at ingest_: it is cheap, but leaves the chart edges, and a large sea has its only name far away. The point can also lie under a
  larger-scale chart.
- _The sign rule as it is_: "only where it fits" drops the names of most small islands.
- _One point, drawn where the labels are now_: loses the sea names (§1).

**Compatibility.** Released apps ignore `LABEL` and draw the class layers as they did, repeats included. A new style with an old archive finds no `_PT` and also draws as
before.

**Cost.** Only tiles with names pay. Reading takes 6 to 9 ms in the median, beside the reading for signs and clearances, so a tile waits only for the longest of the
three. Placing takes 0.9 to 1.5 ms. Charts that others hide are not read, which saved the most. The dangers of step 6 are read beside the
rest and add 0.3 ms to the median tile.

## 6. Test places

`name,zoom,lon,lat`, for a 1280 × 800 screen. "Labels / names" are those of the three classes that are shown.

| Place | Case | Before | Expected |
|---|---|---|---|
| `blakely12,12.03,-122.80,48.56` | The first report; also Lopez and Cypress Island | 11 / 5, Blakeley 3× | One each |
| `blakely13,13,-122.80,48.56` | An island that just fits | Blakeley 4× | 1× |
| `blakely14,14,-122.80,48.56` | Larger than the screen | Blakely 7×, Blakeley 2× | 2× and 1× or none |
| `madison13,13.4,-122.515,47.73` | The second report; three seas on top of each other | No Port Madison | Port Madison, Puget Sound, Salish Sea, 1× each |
| `madison14,14.17,-122.52,47.733` | The hard case: a bay of 1,900 px | 1 label | Port Madison 1×, or none on the screen |
| `spelling14,14,-122.775,48.56` | Chart edge with two spellings | Blakely 4×, Blakeley 2× | 3 / 3 |
| `whidbey12,12,-122.60,48.20` | Long islands and a channel | Whidbey 4×, Camano 3× | 10 / 10 |
| `orcas13,13,-122.90,48.64` | A concave island | Orcas 6× | 8 / 8 |
| `sanjuan11,11,-123.00,48.55` | Crowded; soundings must stay | 29 / 26 | 68 / 67 |
| `mcarthur11,11,-122.88,48.375` | "Mc Arthur" and "McArthur Bank" side by side | 1× | 1×; the zoom 11 test is that it stays one name |
| `bluff13,13,-122.66,48.246` | A point beside an area of the same name | No Blowers Bluff; Whidbey 4× | Blowers Bluff 1×; 7 / 7 |
| `mudbay12,12,-122.841,48.454` | Mud Bay; its namesakes 8,000 px away keep theirs (`-122.897,48.751`) | Mud Bay 1×, Lopez 5× | Mud Bay not shown: shallow soundings fill the bay and win. It shows from zoom 13 |
| `tunnel15,15,-95.0146,29.7072` | A small area across a tile edge | Baytown Tunnel 2× | 1× |
| `tunnel16,16,-95.0146,29.7072` | The same, in more tiles | Baytown Tunnel 3× | 1× |
| `elliott14,14,-122.37,47.60` | Anchorages inside a bay inside two seas | 3 / 2 | 7 / 5 |

**Neighboring tiles** are best checked by decoding: over a block of tiles, no name may have two points closer than 512 px, except where step 6 or two
separate things bring them closer (4 to 6 of thousands in the prototype).

## 7. Method and limits

- **Measured:** the counts of §2 and §4 are of labels that MapLibre placed, read from its placement and joined with the decoded tiles, not only of what is in
  the tiles. The screens are at whole zooms and 1 px per pixel. The data are the 337 charts of the QA database. The clearances and the other classes of §2 come
  from 231 screens around 77 objects and from the screens above.
- **Prototype** (second table of §4): steps 1 to 6 in Python, over whole regions at once. It has names with 16 px of room above the deep and medium soundings, which
  the built rule has not, so it shows more names and hides more soundings.
- **Not tested:** the native apps, and a chart with restricted access in the running server (a unit test covers it).
