# Symbol Placement Audit

_Date: 2026-12-31 · Code: `master` at `0fb2c1d3` · Scope: every icon and text label that the generated style draws on areas and
lines (`crates/njord-symbology/src/layers/`, `layer_factory.rs`), and whether the tile encoder has to place it._

**Status (2026-12-31):** every item is addressed, by decisions D35 to D38 in [`TEST_COVERAGE_AUDIT.md`](TEST_COVERAGE_AUDIT.md) §3. §8 lists each with
what was done. The findings below describe the code as it was audited.

## 1. Conclusion

A client places the symbol of an area in each tile's piece of it, so one area can show several copies, over its own limits.
The tile encoder already places the _signs_ (routes and restrictions) itself (decisions D31 and D32 in
[`TEST_COVERAGE_AUDIT.md`](TEST_COVERAGE_AUDIT.md) §3). Of what is left:

- **Five drawn classes should become signs:** `CBLARE`, `ACHARE`, `RECTRC` areas, `WEDKLP` and `PILBOP`. `PRDARE` is a sixth, of low
  priority.
- **Labels need a different kind of placement:** one per object, which may cross the limits. Clearances of bridges and overhead cables
  come first, because on a line the label is at the line's first point and not at its middle. Then come the names of sea areas,
  land regions and land.
- **Nine classes draw no area symbol yet** and should get theirs as a sign from the start, all but `LOGPON`, a hazard (finding M2 of
  [`S52_ADHERENCE_AUDIT.md`](S52_ADHERENCE_AUDIT.md)).
- **Three need a fill pattern instead:** `MARCUL`, `SNDWAV`, `AIRARE`.
- **Dangers must never go through the "only where it fits" rule**, which would hide them.

**Done on the same day, and not in the findings below.** The information signs `CHINFO06` and `CHINFO07` on the areas of `CTNARE` (11,648
areas), `MIPARE` (984), `SPLARE` (30) and `ICNARE` (none) are in `SIGN` (decision D34). The lines, and the symbols and labels along
them, no longer follow the edge of a chart where that is not a real limit (D33). `TWRTPT` was checked and has the right arrows. Line
numbers are those of the commit above, before these changes.

## 2. How a client places symbols

Read in the MapLibre GL JS copy in `crates/njord-web/vendor/` and in the MapLibre Native fork of the apps, which agree:

| Geometry and placement | Where the symbol goes | Consequence |
|---|---|---|
| Polygon, `point` | In the roomiest spot of each polygon in the tile (its pole of inaccessibility) | One per tile and per chart piece. It moves when the zoom changes the cut. Nothing checks that it fits |
| Line, `point` | **On the first point** of each piece of line in the tile, and nowhere if that is outside the tile | Not the middle, although the comments in `layerable.rs` (`text_layer`), `clearance_label.rs` and `name_label.rs` say so |
| Line, `line-center` | In the middle of each piece | One per tile. A text longer than its line is dropped |
| Line or outline, `line` | Every 250 px by default, or once at the middle of a short one. Outlines are followed too | Turned with the outline. Tile edges cause no copies, because the outline there lies outside the tile |

**Overlap.** A layer that allows overlap always draws. The others are dropped where they collide with something placed earlier,
but copies that do not touch each other all stay.

**S-52** (Presentation Library 4.0, Part I, §8.5.1) wants the symbol in the middle of the area, in each displayed part when the
display splits it, and not drawn when its middle is outside. Njord's signs are stricter: one per stretch, wholly inside.

## 3. Findings by priority

Counts are of the 7,280 `US…` charts in the development database, areas unless stated. **Tiles**: the share whose bounding box
spans more than one tile at the chart's own zoom; it grows with each deeper zoom that the live server cuts. **Edge**: how many touch the
edge of their chart, most of which are pieces of a larger area (inferred). **Narrow**: the share whose bounding box is less than
20 px high or wide at the chart's zoom.

| Priority | Class | Drawn as, and where | Count | Tiles | Edge | Narrow | Fault | Overlap | Needs |
|---|---|---|---:|---:|---:|---:|---|---|---|
| **High** | `CBLARE` | `CBLARE51`, `cblare.rs:33` | 4,772 | 41% | 1,791 | 19% | Repeats per tile and chart; drawn 42 px off the middle, so it can cross the limits or lie outside | Dropped | Sign |
| **High** | `ACHARE` | Anchor and name along the outline, `achare.rs:35-36` | 1,665 (1,419 named) | 58% | 826 | 8% | Repeats around the outline, turned with it. S-52: one `ACHARE51` and one name | Dropped | Sign, with its name |
| **High** | `BRIDGE`, `CBLOHD`, `PIPOHD`, `GATCON`, `CONVYR` | Clearance text, `clearance_label.rs:65-82` | 4,943 lines, 4,671 areas | 5% ¹ | not counted | 91% ¹ | Lines: at one end, and missing in a tile that holds only the middle. Areas: one per tile | Dropped | Label point |
| **Medium** | `RECTRC` areas | Arrows and bearing along the outline, `rectrc.rs:40-48` | 96 | 85% | 90 | 7% | Arrows run around the area, so a one-way track (6 areas) points both ways | Dropped | Sign |
| **Medium** | `WEDKLP` | `WEDKLP03`, `wedklp.rs:25` | 4,564 | 22% | 708 | 37% | Repeats; crosses its limits | Dropped | Sign |
| **Medium** | `PILBOP` | `PILBOP02`, `pilbop.rs:32`; name, `name_label.rs:48` | 135 (51 named) | 61% | 71 | 4% | Repeats; symbol and name can be dropped apart from each other | Dropped | Sign, with its name |
| **Medium** | `BRIDGE` (opening) | `BRIDGE01` along the outline, `bridge.rs:43` | 1,358, and 374 lines | 5% ¹ | not counted | 91% ¹ | On the outline, repeated on a long bridge; missing when the line or outline is shorter than the symbol | Dropped | Label point |
| **Medium** | `SEAARE` | Name, `seaare.rs:16` | 59,761 named | 50% | not counted | 16% | Repeats per tile and chart; drawn 56 px right and 28 px down of the middle | Dropped | Label point |
| **Medium** | `LNDRGN`, `LNDARE` | Name, `lndrgn.rs:33`, `lndare_label.rs:23` | 24,786 and 22,581 named | 19%, 34% | not counted | 48%, 40% | As above, without the offset | Dropped | Label point |
| **Medium** | `BRIDGE`, `OFSPLF` | Name, `name_label.rs:47, 49` | 2,523 and 17 named, and 414 lines | 5% ¹ | not counted | 91% ¹ | As the clearances. The spans of one bridge repeat its name | Dropped | Label point |
| **Medium** | Nine classes, §4.3 | Nothing yet | 10,859 | | | | The symbol is missing | | Sign, when added (`LOGPON`: label point) |
| **Low** | `PRDARE` | Symbol along the outline, `prdare.rs:52` | 317 with a symbol | 28% | 45 | 22% | Repeats around the outline. On land | Dropped | Sign |
| **Low** | `MARCUL` | `MARCUL02`, `marcul.rs:39` | 911 | 8% | 62 | 74% | Repeats; crosses its limits | Dropped | Fill pattern |
| **Low** | `SNDWAV` | `SNDWAV02`, `sndwav.rs:31` | 488 | 52% | 187 | 13% | Repeats; covers others | Allowed | Fill pattern |
| **Low** | `AIRARE` | `AIRARE02`, `airare.rs:29` | 531 | 39% | 143 | 20% | Repeats. On land | Allowed | Fill pattern |
| **Low** | `SBDARE` | Seabed letters, `sbdare.rs:58` | 82,176 | 10% | not counted | 73% | Repeats; crosses its limits | Dropped | Nothing now |
| **Low** | `OBSTRN`, `WRECKS` | Danger symbol and depth, §4.5 | see §4.5 | 17%, 3% ² | not counted | 50%, 89% ² | Repeats per tile | Symbol allowed, depth dropped | Nothing; never hide |
| **Low** | `FSHGRD`, `LNDMRK`, `TUNNEL`, `BERTHS`, `CRANES`, `TIDEWY` | Symbol or name in the area | 9, 28, 18 named, 4, 1, 1 | | | | Repeats | `BERTHS` and `CRANES` symbols allowed | Nothing: too few |

¹ Of all 14,581 `BRIDGE` areas. ² Of the 3,719 `OBSTRN` and 433 `WRECKS` areas with a depth.

"Dropped" also has a cost: a symbol that collides with a sign, a buoy or a light vanishes, and nothing says so.

## 4. Notes

### 4.1 Drawn now, should be signs

Each needs an entry in `LOOKS`, `CLASSES` and `of` of `sign.rs`, and its polygon or outline symbol removed from the style. All the
sprites named here are shipped, unless stated.

- **`CBLARE`.** The offset of 30 px each way (`cblare.rs:35`) makes room for the restriction symbol. It is no longer needed, because signs go around
  each other. 4,742 of the 4,772 areas have a `RESTRN` and so a restriction sign already. `CBLARE51` should rank below it. The symbol also turns with
  the map, where S-52 keeps it upright.
- **`ACHARE`.** S-52 has `ACHARE51`, or `ACHARE02` for category 8 (15 areas). 185 areas have a restriction sign as well.
- **`RECTRC`.** S-52 turns `RECTRC55` to `58` by `ORIENT`, with the bearing beside it, or draws `RECDEF51` without one. 29 of the 96
  areas have `ORIENT`, and 90 are two-way, whose arrow has two heads.
- **`WEDKLP`** and **`PILBOP`** keep their symbols. 37% of the `WEDKLP` areas are narrower than 20 px, so many would appear only
  after zooming in, by `_SZ`.
- **`PRDARE`.** S-52 centers a symbol for quarries, refineries, timber yards, tank farms and wind farms only. The plain forms
  `RFNERY01`, `TNKFRM01` and `WNDFRM51` are not shipped.

**Names.** S-52 ties a name to its symbol (§8.5.1), so for `ACHARE` and `PILBOP` a text layer should read the same `SIGN`
points, which carry the props of their area. It has to wait for `_SZ` as the symbol does. Areas with different names must not share a sign
where they meet, so the name belongs in what decides that.

### 4.2 Labels: one point per object

The sign rule does not suit these. A bridge is typically 4 px wide at its chart's zoom, and a small island's name is usually wider than
the island. "Only where it fits" would remove nearly all of them. They need a point that:

- is computed from the whole object, or from the pieces of the same name that touch, and not from the tile's cut;
- for a line is its middle, and for an area is inside it;
- may let the label cross the limits, and is in one tile only, so that neighboring tiles do not repeat it.

**Clearances come first**, because they are in S-52's Display Base and tell a mariner what fits under. Of the lines that have one,
4,066 are overhead cables and 707 are bridges. The cables are short, 28 px in the median, so at the chart's zoom the label is only
some 14 px off. The error doubles with each zoom, and an app stretches an archive's last tile several zooms.

`line-center` in the style looks like a cheaper fix but is not one: 81% of those cables are shorter than 80 px, about the length of a label
(estimated), and MapLibre drops a text that is longer than its line.

**Names repeat most.** Of 31,146 sea area names (counted per zoom), 9,050 are on more than one chart of that zoom. In 5,120 cases one chart has the
same name on several areas. A large sea still needs a name in view, so its points should repeat at a distance, as signs do.

The points need a tile layer of their own. The clearance and name layers have no geometry filter, so released apps
would draw every label twice if points were added to the class's own layer.

### 4.3 Missing area symbols

| Class | Areas | S-52 symbol (Appendix B) | Note |
|---|---:|---|---|
| `DMPGRD` | 5,145 | `INFARE51` | Already a sign for restrictions |
| `PIPARE` | 2,593 | `INFARE51` | 2,552 have a restriction sign, so little is missing |
| `SWPARE` | 1,817 | `SWPARE51`, "swept to" depth | Sprite not shipped |
| `ACHBRT` | 1,062 | `ACHBRT07`, "Nr" and name | All are named, on 12 charts. Neighboring berths must not share a sign |
| `LOGPON` | 107 | `FLTHAZ02` | A floating hazard, so not by the sign rule: a point as in §4.2, see §4.5 |
| `FAIRWY` | 60 | `FAIRWY51` or `52`, turned | Those of 6,929 areas with a direction. Sprites not shipped |
| `CTSARE` | 37 | `INFARE51` | |
| `OSPARE` | 21 | `CTYARE51` | |
| `ISTZNE` | 17 | `ITZARE51` | Sprite not shipped |

`CHKPNT` and `SUBTLN` lack a symbol too, but the NOAA charts hold no areas of them. The classes that njord does not draw at all
(finding M1) should also start as signs if they are added.

### 4.4 Fill patterns, not placement

S-52 fills these areas with a pattern (Appendix B), which needs no place and shows in any part of the area.

- **`MARCUL`**: `MARCUL02P` is shipped. The rule sets `AP` to the single symbol, and no layer draws it.
- **`SNDWAV`**: `SNDWAV01P` is shipped and `AP` is already set to it, but no layer draws it.
- **`AIRARE`**: there is no pattern sprite yet.

### 4.5 Dangers

`obstrn.rs:57` draws a symbol on areas that are isolated dangers, foul ground, booms, floating hazards, or fish havens of unknown
depth, and `wrecks.rs:109` on isolated dangers only. The depth is on 3,719 `OBSTRN` and 433 `WRECKS` areas (`hazard.rs:101`). Some 2,000
areas are isolated dangers (estimated from a 10% sample, by the water at one point in each), and about 650 `OBSTRN` areas have one of
the other symbols.

A copy in each tile does no harm here, while a missing symbol does. If a placement is ever wanted, it must be the label point of §4.2 and
never the sign rule. The same caution holds for `LOGPON`.

## 5. Constraints on any change

- **Released apps bundle an old style.** It draws the `SY` of polygons, and other symbols at points of several classes. So placed points
  stay in a layer of their own, and polygons keep `SY` (and `LP` where an outline uses it).
- **Region archives end at the chart's own zoom.** A sign that does not fit yet carries `_SZ`, the zoom from which it does.
- **Signs share the room.** Every class added competes with the restriction signs, so precedence in `LOOKS` matters.

## 6. Checked, nothing needed

- **Point objects** have a real position, so their symbols and labels need no placement.
- **Placed already** by `SIGN`: `TSSLPT`, `RCTLPT`, `TWRTPT`, `DWRTPT`, `TSSRON`, `TSSCRS`, `PRCARE`, and the restriction symbols of all classes.
- **Fill patterns** (`DRGARE`, `ICEARE`, `TSSCRS`, `UNSARE`, `LNDRGN`, `OBSTRN`, and the base map's glaciers and reefs) have no
  single place.
- **Symbols and text along lines** are meant to repeat: `RECTRC` lines (4,606), `FERYRT` (496), the bearings of `NAVLNE`, `RCRTCL`,
  `DWRTCL` and `RADLNE`, and the label of `RDOCAL` lines (37).
- **`line-center` on short lines**: `GATCON` (504 lines with a symbol) and the symbols and depths of `OBSTRN` lines (271 with a depth). A long one can repeat per tile, which is harmless.
- **Rules without data**: the NOAA charts hold no areas of `NEWOBJ`, `RTPBCN` or `RADRFL`, no `TSSLPT` without `ORIENT`, no
  `CONVYR` or `PIPOHD` marked radar conspicuous, and no class unknown to S-57. If such areas appear, the same faults do.
- **Lines and fills only**: every other registered class draws no icon or text on its areas and lines. The inland classes `HRBBSN`, `NOTMRK`, `LKBSPT` and `EXCNST` draw nothing.

**Found on the way:** `BERTHS` and `TUNNEL` label a point twice, because `area_layer_with_text` accepts points and a point label
follows it. Collision hides the second copy.

## 7. Method and limits

Every module and the registry were read, and the look-up tables of the S-52 draft (Part I, Appendices B and D) were compared. No tile
was rendered and no style was run, so faults follow from the code and the data, not from screenshots.

- "Tiles" and "Narrow" use bounding boxes, not the shape. A narrow diagonal area counts as wide, so fewer signs fit than the table suggests.
- "Edge" allows 0.000001 degrees, and includes areas that merely end there.
- The low accuracy mark on hazard areas (`low_accuracy.rs:92`) could not be counted: no feature checked here has `QUAPOS`, probably because these charts were
  ingested before njord read it (inferred). It is a hazard's mark, so §4.5 applies.

## 8. Checklist

A box is checked when the change is made and pinned by a test, or when leaving it is a decision.

### High

- [x] `CBLARE`: a sign, below the restriction sign (D36)
- [x] `ACHARE`: a sign, with its name (D36). The anchor comes before a sign that only restricts anchoring, and after one that prohibits it
- [x] Clearances of `BRIDGE`, `CBLOHD`, `PIPOHD`, `GATCON`, `CONVYR`: label points (D37), and `CRANES` with them. A higher clearance waits for a
  closer zoom where it could be read as that of a lower object

### Medium

- [x] `RECTRC` areas: a sign turned by `ORIENT`, with the bearing, or `RECDEF51` without one (D36)
- [x] `WEDKLP`: a sign (D36)
- [x] `PILBOP`: a sign, with its name (D36)
- [x] `BRIDGE01` of an opening bridge: once, at the bridge's label point (D37)
- [x] `SEAARE`, `LNDRGN`, `LNDARE` names: one for each thing, repeated only on a large one (D38, [`AREA_LABEL_DECLUTTER.md`](AREA_LABEL_DECLUTTER.md))
- [x] `BRIDGE` and `OFSPLF` names: label points (D37)
- [x] The nine classes of §4.3 (D36): `DMPGRD`, `PIPARE` and `CTSARE` with `CHINFO07`, `OSPARE` with `CTYARE51`, `SWPARE` with its depth, `ACHBRT` with
  its number, `FAIRWY` with a direction and `ISTZNE`. `SUBTLN` as well. `LOGPON` has `FLTHAZ02` at a label point (D37). `CHKPNT` stays without: no
  area of it is on the NOAA charts

### Low

- [x] `PRDARE`: a sign, for the five categories that S-52 gives one (D36)
- [x] `MARCUL`, `SNDWAV`, `AIRARE`: a fill pattern, or the single symbol in a small area (D35)
- [x] `SBDARE`: nothing, as recommended. The letters yield to every other label
- [x] `OBSTRN`, `WRECKS`: nothing, on purpose. A danger may be drawn twice but never hidden
- [x] `FSHGRD`, `LNDMRK`, `TIDEWY`: nothing, too few. `TUNNEL` names are label points and `CRANES` clearances too (D37)
- [x] `BERTHS` and `TUNNEL` label a point once (D35)

### What a client sees

- The style of released apps does not read the placed points, so it draws the same as without them.
- Accepted on 2026-12-31: at the mouth of the Harlem River (`13,-73.921,40.876`) the lowest clearance, "clr cl 5ft", covers the depth of an 11 ft
  obstruction from zoom 12 until zoom 14. It may not wait (D37), and beside its bridge it could be read as that of the Henry Hudson Bridge.
- With the new style and an old region archive, `CBLARE`, `ACHARE`, `WEDKLP`, `PILBOP`, `PRDARE` and `RECTRC` areas have no symbol until the archive is
  downloaded again. Clearances, names, farms and sand waves are drawn as before.
