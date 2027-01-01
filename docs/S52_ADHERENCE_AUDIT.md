# S-52 Adherence Audit

_Audit date: 2026-12-30 · Code: `master` at `7820ac53` · Scope: what njord draws from S-57 data, which is the symbology
rules (`crates/njord-symbology`), the tile encoder, the generated MapLibre style and the shipped colors and sprites.
The MX Mariner apps, which draw the same style in their own code, are out of scope._

**Status (2026-12-30):** the Critical and High findings are fixed after the audit, except that njord will not draw the zones of
confidence (`M_QUAL`, part of H13). The fixes are decisions D21 to D34 in [`TEST_COVERAGE_AUDIT.md`](TEST_COVERAGE_AUDIT.md) §3. The findings below describe the code as it was
audited; §9 says what is done and what each fix leaves open.

## 1. Summary

Njord does not claim to follow S-52 strictly, and it is not an ECDIS. This audit therefore separates three things:
**defects**, where the chart tells the mariner something S-52 would not; **gaps**, where S-52 information is missing; and
**deliberate departures** (§7), which are recorded decisions and not findings.

| Importance | Count | Meaning |
|---|---:|---|
| **Critical** | 5 | The chart can make dangerous water look safe, hide a danger, or give a navigation mark the wrong meaning |
| **High** | 14 | Safety information is missing or wrong, but something on the chart still warns, or the case is rarer |
| **Medium** | 17 | Wrong or missing information with little direct effect on safety |
| **Low** | 8 | Line weights, colors and other cosmetic differences |

The most important results:

1. **Wreck areas draw nothing at all** (C1).
2. **Wrecks deeper than 6 m, or of unknown depth and category, look non-dangerous**, with no depth (C2).
3. **Water without chart data is drawn in the color of safe deep water** (C3).
4. **There is no safety contour and there are no depth contours** (C4).
5. **Some safe-water and special-purpose marks are drawn as lateral marks** (C5).

Many findings share a few causes, so §8 suggests an order of work that is shorter than the list.

## 2. Method and limits

**References.** The free text of the S-52 Presentation Library: Edition 4.0.0 Part I with Appendices A (colors), B (areas,
plain boundaries), D (lines) and F (simplified points). It is a **clean draft** of September 2014, so section numbers
below are the draft's. Symbol meanings were checked in the Part I Addendum, Edition 4.0.3. All are in
[`reference_material/s52_s57_spec/`](reference_material/s52_s57_spec/README.md). The edition in force is sold by the IHO
and was not available. One known error in the draft is corrected here: the `WRECKS05` row `WATLEV3` → `WRECKS01` should
read `WATLEV5`.

**What was compared.** Every registered object class against its look-up rows, and the conditional procedures of
§13.2 against the code that stands in for them. Njord has one symbol set, so it was compared with S-52's *simplified*
symbols and *plain* boundaries. Appendices C and E (symbolized boundaries, paper chart symbols) were not reviewed.

**Evidence.** Each finding is marked:

- **[run]**: confirmed by running the rule. A throwaway program called `LayerFactory::pre_tile_encode` and
  `LayerFactory::layers` with the default depths and the shipped colors. It is not in the repository.
- **[read]**: from reading the code and the specification only.

No tile was rendered, no real chart was inspected, and the test suite was not run. How often each case occurs in NOAA data
was **not** measured, and it could move a finding up or down.

Paths without a directory are under `crates/njord-symbology/src/layers/`.

## 3. Critical

| # | Where | Njord | S-52 | Fix |
|---|---|---|---|---|
| **C1** [run] | `wrecks.rs:64-71` | The only `WRECKS` style layer is filtered to points. A wreck encoded as an **area** has no fill, outline, symbol or depth, even when it is an isolated danger. D19 in `TEST_COVERAGE_AUDIT.md` notes it as not covered. | `WRECKS05` (§13.2.20) fills the area by `WATLEV`, outlines it, and adds the isolated danger symbol or the depth. `CATWRK` 3: dashed `CHBLK` outline (App. B). | Add area fill, outline and symbol layers |
| **C2** [run] | `wrecks.rs:30-46` | (a) Submerged, no `VALSOU`, no `CATWRK` → `WRECKS04`, "non-dangerous wreck". (b) `VALSOU` over `safetyDepth` (6 m) → `WRECKS04` with no depth, so a wreck at 7 m looks harmless to a vessel drawing 8 m. (c) `VALSOU` at or under it → `DANGER01` with no depth, though the comment at line 20 promises one. (d) `CATWRK` 2, 4 and 5 ignore `VALSOU`. | A known depth is always shown: `DANGER01` or `DANGER02` with the sounding. Without a depth, `WRECKS04` is only for `CATWRK` 1 with `WATLEV` 3, and the default is `WRECKS05`, dangerous (§13.2.20). | Follow the procedure: test `VALSOU` first, then the table, defaulting to `WRECKS05`. Give `WRECKS` the depth label layers `OBSTRN` has |
| **C3** [run] | `base/ocean.rs`, `base/lakes.rs`, `background.rs` | The Natural Earth ocean is filled with `DEPDW`, the color of water deeper than `deepDepth`, and the bathymetry with `DEPMD`. Where no chart covers the water, the display looks like surveyed deep water. Nothing but the chart outlines marks the difference. | Areas without data are `NODTA` gray with the pattern `NODATA03` (§10.1.8). Non-HO data needs the `NONHODAT` boundary and an indication to refer to the official chart (§10.1.7, §10.1.8). | Give the base map colors that are not the depth palette, or fill with `NODTA`. Add `NODATA03` (the sprite is shipped), at least at zooms where charts are expected |
| **C4** [run] | `layer_factory.rs`, `depare.rs:27-33` | `DEPCNT` is not registered, so **no depth contour is drawn**. The edges of depth areas are all the same 0.5 px `CHGRD` line, so nothing sets the safety contour apart from any other edge. | `DEPCNT03` (§13.2.2) and `DEPARE03` (§13.2.1): the safety contour is 2 units wide in `DEPSC`, Display Base, visible at all scales, and moves to the next deeper contour if the chosen one is not in the data. Others are thin `DEPCN` lines. Labels are optional. | Register `DEPCNT`. Draw the edge between water above and below `safetyDepth` as the safety contour |
| **C5** [run] | `bcnlat.rs:17-35`, `boylat.rs:14-57`, `boysaw.rs:15-20`, `bcnsaw.rs`, `boyspp.rs:25-28`, `bcnspp.rs:26-29` | The first `COLOUR` picks the symbol, whatever the class. A red and white **safe-water beacon** gets `BCNLAT21` or `15`, a red lateral beacon. A **special-purpose** mark whose first color is red or green gets a lateral symbol (`BOYLAT14`, `BOYLAT23`, `BCNLAT21`, `BCNLAT16`). A **safe-water buoy** with white listed first gets `BOYSPP11`, special purpose. | The class decides: `BOYSAW` → `BOYSAW12`; `BCNSAW` → `BCNSAW13`/`21`; `BOYSPP` → `BOYSPP11`/`15`/`25`/`35` or `BOYSUP02`; `BCNSPP` → `BCNSPP13`/`21` (App. F). | Pick the symbol family by class. Use color only within `BOYLAT` and `BCNLAT` |

## 4. High

### Dangers and depths

| # | Where | Njord | S-52 | Fix |
|---|---|---|---|---|
| **H1** [run] | `uwtroc.rs:25-28` | A rock's `VALSOU` is never used. A rock at a known 25 m gets the same symbol as one of unknown depth, and no depth is shown. | `OBSTRN07` (§13.2.5): with `VALSOU`, `DANGER01` or `DANGER02` and the sounding, or `UWTROC04` for `WATLEV` 4 and 5. | Use `VALSOU`; add depth labels |
| **H2** [run] | `obstrn.rs:66, 133, 191-200` | `VALSOU` counts only if the **first** `QUASOU` says the depth is known. Without `QUASOU` it is dropped: a 4 m obstruction and a 25 m one both get `OBSTRN01` and no depth. | `OBSTRN07` uses `VALSOU` whenever it is given. | Drop the `QUASOU` condition |
| **H3** [run] | `obstrn.rs:143-151` | `QUASOU` 3 or 4 **replaces** the danger symbol with `LOWACC01` and removes the depth, so a doubtful 4 m obstruction is no longer drawn as a danger. | `LOWACC01` is drawn *beside* the symbol, and for low positional accuracy (`QUAPNT02`, §13.2.8), not for doubtful soundings. | Keep the symbol and the depth |
| **H4** [run] | `obstrn.rs:27-60` | Obstruction **areas** and **lines** show no depth. An area gets only a fill, its pattern and a dashed line, with a symbol just for an isolated danger. A line is always dashed `CHGRD`. | Area: sounding or `ISODGR01`, with a dotted `CHBLK` boundary when dangerous. Line: dotted or dashed `CHBLK` by depth, with the sounding (§13.2.5). | Add depth labels and danger outlines |
| **H5** [read] | `njord-db/src/charts.rs:372-375` | `SCAMIN` is applied in the query, before anything asks whether a hazard is an isolated danger. An isolated danger therefore disappears when zoomed out. | `UDWHAZ05` (§13.2.19) sets its `SCAMIN` to infinite and makes it Display Base. | Classify at ingest, or exempt hazards from the filter |
| **H6** [read] | `application.json`, `SymbologyConfig` | Depths are server settings (3, 6 and 9 m), the same for every vessel. `safetyDepth` also serves as the safety contour. | The mariner chooses all four. Safety depth and safety contour default to 30 m (§10.6.2). | Let the client set them. At the least, show the values in use |

### Restrictions, traffic and marks

| # | Where | Njord | S-52 | Fix |
|---|---|---|---|---|
| **H7** [run] | `resare.rs:18-50` | **No restriction symbol is ever drawn.** `RESARE` exists only as an area and its symbol layer accepts only points. All restricted areas look alike: a dashed magenta line. In addition, anchoring overwrites entry when both apply, and the other `RESTRN` and all `CATREA` values are ignored. | `RESARE04` (§13.2.9): a centered symbol by restriction, entry first (`ENTRES51`/`61`/`71`), then anchoring, fishing, and so on; `CTYARE71`/`RSRDEF51` for the rest. | Use an area symbol layer; follow the ranking |
| **H8** [run] | 18 classes | `RESTRN` is read only for `RESARE`. A no-anchoring rule on a fairway, cable area, pipeline area or traffic lane is not shown. | `RESTRN01`/`RESCSP02` (§13.2.10-11), called from the area look-up rows of 18 classes (App. B). | One shared helper, used by H7 too |
| **H9** [run] | `tsslpt.rs:16-28`, `tssron.rs`, `tsscrs.rs`, `dwrtpt.rs` | Traffic lanes carry `RCTLPT52`, the arrow of a *recommended* direction. A lane without `ORIENT` draws nothing. Arrows can vanish by label collision (`icon_allow_overlap: false`). Roundabouts and crossings have only an outline. Deep water routes have the right arrows but no boundary or `DWRTPT51`. | `TSSLPT51` turned by `ORIENT`, or `CTNARE51` with a caution text; `TSSRON51`; `TSSCRS51` with the pattern `TSSJCT02`; `DWRTPT51` (App. B). | Use `TSSLPT51`, which is already shipped, and allow overlap. The other symbols need new sprites |
| **H10** [run] | `curent.rs:36-39`, `rdocal.rs:37-44` | Arrows turned by `ORIENT` have no map rotation alignment. For points MapLibre then aligns them to the screen, so **a current arrow points the wrong way as soon as the chart is not north-up**. Two-way calling-in points also use the one-way symbol. | Turned from true north (§9.2). `RDOCAL03` for two-way. | Set `IconRotationAlignment::Map` on both; `RDOCAL03` is already shipped |
| **H11** [run] | `lights.rs:26-74` | `LITVIS` is ignored: an **obscured** sector is drawn as a normal lit arc. Only the first `COLOUR` counts, so white-red and white-green lights are yellow. Floodlights, strip lights and directional lights are drawn as ordinary ones, and an aero light of 10 M or more gets the major light ring. | `LIGHTS06` (§13.2.4): a dashed arc for `LITVIS` 3, 7 and 8; `LIGHTS11`/`12` for those pairs; `LIGHTS81`/`82` for flood and strip lights; aero, air obstruction and Morse lights never get the ring; a directional light's flare follows `ORIENT`. | Extend the rule |
| **H12** [run] | `boylat.rs:38-57`, `boyspp.rs:18-24` | Pillar and spar **buoys** get **beacon** symbols (`BCNLAT21`/`22`, `BCNSPP21`), so a floating mark looks fixed. ODAS buoys (`CATSPM` 9) and superbuoys lack `BOYSUP02`. (`BOYLAT` with `CATLAM` is right.) | `BOYSPP35` for special-purpose pillar and spar; `BOYSUP02` for superbuoys and ODAS (App. F). | Fix with C5 |

### Data quality and completeness

| # | Where | Njord | S-52 | Fix |
|---|---|---|---|---|
| **H13** [read] | `njord-s57/src/ogr.rs`, whole pipeline | `QUAPOS` is never read, so nothing is marked as approximate: no low-accuracy coastlines (`LOWACC21`), hazards (`LOWACC01`) or soundings. `M_QUAL` (zones of confidence) is not registered. **Dates are ignored too**: an object outside `DATSTA`-`DATEND` or `PERSTA`-`PEREND`, such as a seasonal buoy in winter, is still drawn. | `QUAPOS01`, `QUALIN01`, `QUAPNT02` (§13.2.6-8). Objects must not be displayed outside their dates unless asked for (§10.4.1). | Read `QUAPOS` at ingest. Filter by date in the client's style, because tiles are cached |
| **H14** [run] | `layer_factory.rs` | `PIPSOL`, **submarine pipelines**, is not registered: charts show pipeline areas but no pipelines. Unknown classes are dropped in silence. No overscale warning is given, and grossly enlarged areas are not marked. | `PIPSOL05` (App. D). Unknown objects as `QUESMRK1` (§10.1.1). Overscale factor and `OVERSC01` (§10.1.10). | Register `PIPSOL`; show an overscale factor in the client |

## 5. Medium

| # | Where | Finding |
|---|---|---|
| **M1** [run] | `layer_factory.rs` | **41 classes S-52 symbolizes have no rule here.** Beyond `DEPCNT` (C4), `PIPSOL` and `M_QUAL` (H13, H14): tides and streams (`TS_FEB`, `TS_PAD`, `TS_PNH`, `TS_PRH`, `TS_TIS`, `T_HMON`, `T_NHMN`, `T_TIMS`), `LOCMAG`, `MAGVAR`, `M_NSYS` (buoyage system), `M_NPUB`, `WATTUR`, `ARCSLN`, `ASLXIS`, `RDOSTA`, `RSCSTA`, `HRBFAC`, `SMCFAC`, `DRYDOC`, `GRIDRN`, the limits `ADMARE`, `CONZNE`, `COSARE`, `CUSZNE`, `EXEZNE`, `FRPARE`, `FSHZNE`, `HRBARE`, `STSLNE`, `TESARE`, and land features `RAILWY`, `ROADWY`, `RAPIDS`, `SLOTOP`, `SPRING`, `VEGATN`, `WATFAL`. |
| **M2** [run] | 13 classes | **The centered area symbol is missing**, either because the symbol layer accepts only points, as in H7, or because there is none: `ACHBRT`, `CHKPNT`, `CTSARE`, `DMPGRD`, `FAIRWY`, `ISTZNE`, `LOGPON`, `OSPARE`, `PIPARE`, `SUBTLN`, `SWPARE`, and `TSSCRS`, `TSSRON` (H9). |
| **M3** [read] | `swpare.rs` | Swept areas lack the text "swept to" with the depth, and `SWPARE51`. |
| **M4** [run] | `slcons.rs:16-23` | Shoreline construction uses the `LNDARE` rule: land fill, solid line, land symbol for points. A submerged or covering breakwater looks like dry land. `SLCONS04` (§13.2.13): dashed for `WATLEV` 3 and 4 and `CONDTN` 1 and 2, wide for wharves and seawalls, `MORFAC03` for points. |
| **M5** [run] | `topmar.rs:47-60` | A topmark is "floating" whenever *any* object refers to it, so topmarks on **beacons** get the sloping buoy form (`TOPMAR02`, not `22`). `TOPMAR01` (§13.2.18) tests the class. The class names are already there in `_ASOC`. (S-52's simplified set has no topmarks.) |
| **M6** [run] | `depare.rs:42-55` | A missing `DRVAL1` or `DRVAL2` gives a **black** area. S-52: both unknown → `NODTA`, `PRTSUR01`, 2-unit line; `DRVAL2` missing → taken from `DRVAL1`. |
| **M7** [run] | `depare.rs:46-55`, `isolated_danger.rs` | At an exact threshold the fill and the hazard test disagree: a 6 m area is filled as unsafe (`<=`), while `is_isolated_danger` treats it as safe water (`>=`, as S-52). The safety contour (D23) follows S-52 too, so on a chart with a contour of exactly `safetyDepth` it runs along the shallow side of a strip filled as unsafe. |
| **M8** [read] | `depare.rs`, `drgare.rs` | No shallow water pattern `DIAMOND1` and no two-shade option (§10.5.7, §13.2.14). On a display that is wholly shallow, nothing says so. |
| **M9** [run] | `obstrn.rs:70-84, 153` | Foul ground (`CATOBS` 7) points draw `OBSTRN01`, an obstruction; S-52 has `FOULGND1`. Fish havens show `FSHHAV01` instead of a danger symbol by depth. Obstruction areas are always filled by depth. |
| **M10** [run] | `siltnk.rs:43-50` | Water tower symbols are **swapped**: the conspicuous one gets `TOWERS02`, the plain one `TOWERS12`. No `CATSIL` gives a silo, not `TNKCON02`/`12`. |
| **M11** [read] | `lndmrk.rs`, `buisgl.rs`, `prdare.rs`, `forstc.rs` | Towers use the water tower symbols, not `TOWERS01`/`03`. Plain monuments, windmills, dish aerials and forts use the conspicuous symbol. Temples have no `BUIREL04`/`14`. A single building draws `LNDARE01` for every function and prominence, not `BUISGL01`/`11` and its variants. |
| **M12** [run] | `splare.rs:3, 18` | `SPLARE` is described as a "spoil area". It is the **seaplane landing area**. S-52: `CTYARE51` for areas, `CHINFO06` for points; njord draws `CHINFO07`. |
| **M13** [read] | `fairwy.rs`, `rcrtcl.rs`, `rectrc.rs`, `dwrtcl.rs` | Fairways have no name or direction arrow. Recommended route centerlines are solid and in `PLRTE`, the color reserved for the mariner's **planned route**, without direction. Deep water centerlines have no direction. Recommended tracks encoded as areas have no symbol or outline of their own. |
| **M14** [read] | `soundings.rs`, `soundg.rs` | Tenths are dropped from `deepDepth` (9 m) on; S-52 keeps them to 31 m (§13.2.15). Truncation makes meters read shallower, which is safe, but **feet are rounded up from 0.9**, so a depth can read up to 0.1 ft too deep. No marks for swept or doubtful soundings. |
| **M15** [run] | 38 symbol layers | Symbols that should stay upright on screen are fixed to the map and turn with it (§9.2), among them `OBSTRN`, `WRECKS`, `UWTROC`, `LNDARE`, `SILTNK`, `HULKES`, `BRIDGE`. It is the reverse of H10. |
| **M16** [read] | `fshfac.rs`, `lakare.rs:17-23`, `gatcon.rs` | Fishing facility areas set a pattern that no layer draws. Lakes are filled with `DEPDW`, the safe-water color, not `DEPVS`. Gates without a listed `CATGAT` draw nothing; S-52 has `GATCON04`. |
| **M17** [read] | whole style, web UI | No display categories, viewing groups or text groups, and no selectors for `SCAMIN`, dates, accuracy or full light sectors (§10.3.4.4, §14.3, §14.5). Draw order is a hand-made list, not S-52 priorities 0-9 with text last (§10.3.4.1). No scale boundaries (§10.1.9). These are ECDIS functions: decide which njord wants. |

## 6. Low

| # | Where | Finding |
|---|---|---|
| **L1** [read] | `coalne.rs:18` | The coastline is always dashed. S-52: solid, with dashes only for some `CATCOA` values. |
| **L2** [read] | `cblohd.rs`, `convyr.rs`, `pipohd.rs`, `bridge.rs` | Overhead cables and conveyors are 0.5 px lines; S-52 has 3-4 units, because they are a danger to masts. Overhead cables lack the radar symbol `RACNSP01`. |
| **L3** [read] | `tssbnd.rs`, `twrtpt.rs`, `prcare.rs`, `cblsub.rs`, `feryrt.rs`, `fshgrd.rs`, `newobj.rs` | Wrong color, weight or dash: for example `TRFCF` for `TRFCD`, plain dashes for `CBLSUB06`, black for magenta ferry areas. |
| **L4** [read] | `mipare.rs`, `ctnare.rs`, `prcare.rs`, `achare.rs` | Areas use the point symbol instead of `CTYARE51`, `CTNARE51`, `PRCARE51` or a centered `ACHARE51`. |
| **L5** [read] | `damcon.rs`, `buaare.rs`, `causwy.rs`, `slogrd.rs`, `iceare.rs`, `docare.rs`, `canals.rs` | Fill or line differs from the look-up row. |
| **L6** [read] | `canals.rs`, `rivers.rs`, `dykcon.rs`, `airare.rs`, `runway.rs`, `cranes.rs` | The fill is drawn after the class's own line or symbol and covers part of it. |
| **L7** [run] | sprite sheet | `DISMAR06`, `SISTAT03`, `SISTAW03` and `OBSTRN02` are not in the 4.0.3 catalogue, which has `DISMAR03`/`04` and `SISTAT02`. OpenCPN's symbol file has the first and the last. Where the other two come from was not traced. |
| **L8** [read] | `bcnlat.rs:31-33` | A beacon without `BCNSHP` gets the question mark `BCNDEF13`; S-52 has a default per class (`BCNLAT15`/`16`, `BCNSPP21`, `BCNSAW13`). |

## 7. What conforms, and what departs on purpose

**Conforms:**

- **Colors.** All tokens of Appendix A are present in Day, Dusk and Night, and match its CIE values to within 12 of 255 per
  channel (compared by script).
- **Isolated dangers** for points and obstruction areas: `isolated_danger.rs` follows the core of `UDWHAZ05` and `DEPVAL02`.
- **Depth shading** by four shades plus drying, and dredged areas, for areas with both depths given.
- **Marks:** lateral buoys with `CATLAM`, cardinal and isolated danger marks, light floats and vessels, fog signals, radar
  reflectors, racons.
- **Light descriptions**, sector bearings, seabed abbreviations, drying heights, and `SCAMIN` for ordinary objects.
- **Areas and lines:** separation zones and lines, unsurveyed areas, pontoons, hulks, oil barriers, navigation lines.

**Deliberate departures**, recorded in the code or in [`TEST_COVERAGE_AUDIT.md`](TEST_COVERAGE_AUDIT.md) §3:

- Names of buoys, beacons and daymarks are not drawn (D17). S-52 lets a mariner turn them off.
- Depth labels are thinned on a crowded chart (D18).
- `safetyDepth` stands for the safety contour, and hazards are compared with the depth areas of their own chart only (D19).
- Water outside the charts is an area without data, but there is no `NONHODAT` boundary around the base map, and nothing in
  words that refers to the official chart (D22).
- The safety contour is not drawn where safe water meets land or an unsurveyed area, and contours carry no labels, which S-52
  leaves to the mariner (D23).
- The safety depths are the server's, not the mariner's, because the tiles and the region archives are built with them. The style
  states them (D30).
- Objects outside their dates are hidden only in a style that is asked for with a date (D30), because a tile or a bundled style
  cannot know the day.
- The zones of confidence (`M_QUAL`) are not drawn, and nothing offers to show them (H13). S-52 leaves them to the mariner. The marks on
  positions of low accuracy are drawn (D29).
- Low accuracy is thick dashes on a line, not S-52's hollow boxes, and is not marked on soundings (D29). Pipelines have no circles
  between their dashes (D28).
- The information sign of an area is `CHINFO06` or `CHINFO07`, not `INFARE51` (D34, D36).
- A clearance that could be read as that of a lower object beside it waits until the user zooms in (D37).
- The overscale warning is a factor in the web UI, with no pattern on the chart.
- A traffic lane narrower than its arrow on the screen has none until the user zooms in (D31), and the same goes for a restricted
  area and its symbol (D32). S-52 draws the symbol over the limits. The signs of cautions and information (D34) and of all other areas (D36) follow the same rule.
- Isolated dangers in shallow water are not offered as an option; horizontal clearance is shown; heights can be in feet; a
  drying rock ledge has no `RCKLDG01` pattern.

## 8. Suggested order of work

1. **Hazard depths** (C1, C2, H1-H4). `WRECKS`, `UWTROC` and `OBSTRN` need the same thing: test `VALSOU`, choose the danger
   symbol, show the depth, for points, lines and areas. One shared helper covers it.
2. **Mark symbols by class** (C5, H12, L8), a contained change in five files.
3. **Point filter on area symbols** (H7, H8, M2). `point_layer_from_symbol` accepts only points by default
   (`layerable.rs:150-153`), so an area class that uses only it draws no symbol. A test can catch this: every class with
   `SY(...)` in Appendix B should have a symbol layer that accepts polygons.
4. **Rotation alignment** (H10, M15), a mechanical change that also lends itself to a test.
5. **Safety contour and no-data water** (C4, C3). Both change how the whole chart looks, so decide the design first.
6. **Small, certain fixes:** H9's arrow, M5, M6, M10, M12.
7. **Decisions rather than fixes:** H6, H13, H14's overscale warning and M17 say how far njord should go toward ECDIS behavior.

Most of these change the tiles or the style, so the fixtures in `testdata/` and the `conformance/` goldens change with them,
and cached tiles and region archives must be rebuilt.

**Found on the way:** `docs/SOUNDING_DECLUTTER.md` does not exist, although `README.md` (which is also `CLAUDE.md`), `RELEASE_NOTES.md`,
`TEST_COVERAGE_AUDIT.md` and `soundg.rs` refer to it.

## 9. Checklist

One box per finding, by importance. §8 gives the suggested order. Check a box when the change is made and pinned by a test, or
when the difference is accepted on purpose; in that case add it to §7. Items marked **(decide)** need a decision before any code.

### Critical

- [x] **C1** Draw wreck areas: fill, outline, and symbol or depth (D21)
- [x] **C2** Choose wreck symbols by `VALSOU` first, default to `WRECKS05`, and show the depth (D21). On a crowded chart a label can
  still give way until the user zooms in (D18), but a deep wreck's no longer gives way to a sounding
- [x] **C3** Stop drawing water without chart data as safe deep water (D22). Decided: `NODTA` with `NODATA03` at every zoom, for
  the ocean and the lakes; no bathymetry
- [x] **C4** Register `DEPCNT` and draw the safety contour (D23). Decided: 2 px `DEPSC` over 1 px `DEPCN` contours, built in the
  tile encoder from the chart's depth areas; no labels
- [x] **C5** Pick buoy and beacon symbols by object class, and use color only for lateral marks (D24)

### High

- [x] **H1** Use `VALSOU` for rocks and show the depth (D25)
- [x] **H2** Use an obstruction's `VALSOU` whatever `QUASOU` says (D25)
- [x] **H3** Keep the danger symbol and depth when the sounding is doubtful (D25)
- [x] **H4** Show depths and danger outlines on obstruction areas and lines, and place an obstruction's deep label before the
  soundings, as a wreck's is (D25)
- [x] **H5** Keep isolated dangers visible at every scale, whatever their `SCAMIN` (D30): at every zoom their chart is drawn at.
  They are not a display category of their own (M17)
- [x] **H6** Show the depths in use (D30). Decided: they stay a setting of the server, because the tiles and the region archives
  are built with them. The style states them in its `metadata`, and the web UI shows them. The MX Mariner apps do not yet
- [x] **H7** Draw restricted area symbols, entry restrictions first (D27)
- [x] **H8** Show `RESTRN` on the other classes that carry it (D27), but for `TESARE`, which nothing draws (M1). H7's and H8's
  symbols are placed as the arrows of H9 are: within the limits of their area, clear of each other, and one where areas with
  the same restriction meet (D32)
- [x] **H9** Traffic lanes: `TSSLPT51`, `CTNARE51` without a direction, and the roundabout, crossing and deep water symbols (D28).
  The arrow is drawn where it fits between the limits of its lane, clear of the next one, and not at all in a lane too narrow
  for it at that zoom (D31). So are the other symbols of the route areas and `PRCARE` (D32)
- [x] **H10** Align `CURENT` and `RDOCAL` arrows to the map, and use `RDOCAL03` for two-way (D28)
- [x] **H11** Lights: `LITVIS`, color pairs, `CATLIT`, and no major light ring for aero lights (D26). Left out: the dashed line as
  long as a directional light's range, the question mark for one without `ORIENT`, and the second flare angle for lights that
  share a position
- [x] **H12** Use buoy symbols for pillar and spar buoys, and `BOYSUP02` for superbuoys and ODAS (D24 for `BOYSPP`, D28 for
  `BOYLAT` without `CATLAM`)
- [x] **H13** Read `QUAPOS`, and hide objects outside their dates (D29, D30). Dates are compared only when a client asks for the
  style with `?date=YYYYMMDD`, which the web UI does and the MX Mariner apps do not yet
- [x] **H13, zones of confidence: not doing.** Decided 2026-12-30: `M_QUAL` is not registered, and there is no control to show or
  hide data quality (§7)
- [x] **H14** Register `PIPSOL`, draw objects of unknown class as `QUESMRK1`, and warn of overscale (D28). Decided: the web UI
  shows the overscale factor. No `OVERSC01` pattern, and the MX Mariner apps show neither. Ingest logs the classes that have no rule

### Medium

- [ ] **M1** Go through the 41 classes without a rule: add each, or record why not **(decide)**
- [x] **M2** Add the missing centered area symbols (13 classes): `TSSCRS` and `TSSRON` (D28), `LOGPON` (D37), the others as signs (D36). `CHKPNT`
  has none, since no chart has an area of it
- [x] **M3** Show the swept depth on `SWPARE`, in the bracket `SWPARE51` (D36). It is left out where another symbol or a lesser sounding is in the way
- [ ] **M4** Give `SLCONS` its own rule, so submerged structures do not look like land
- [ ] **M5** Use the upright topmarks on beacons
- [ ] **M6** Stop filling depth areas with black when a depth is missing
- [ ] **M7** Make the depth fill and the hazard test agree at the exact threshold
- [ ] **M8** Shallow water pattern and two-shade option **(decide)**
- [x] **M9** Foul ground as `FOULGND1`, and fish havens by depth (D25)
- [ ] **M10** Swap the water tower symbols back, and default `SILTNK` to a tank
- [ ] **M11** Correct the landmark, building, production area and fort symbols
- [ ] **M12** Treat `SPLARE` as a seaplane landing area
- [ ] **M13** (Done for the arrows of fairways and the symbols of recommended tracks that are areas, D36.) Fairway names, route directions, and no `PLRTE` on charted routes
- [ ] **M14** Stop rounding feet up, keep tenths to 31 m, and mark swept and doubtful soundings
- [ ] **M15** Keep symbols without a direction upright on a rotated chart (38 layers)
- [ ] **M16** Fix the fishing facility pattern, the lake fill and the default gate symbol
- [ ] **M17** Display categories, viewing groups, draw priority and scale boundaries **(decide)**

### Low

- [ ] **L1** Draw the coastline solid, except for the `CATCOA` values S-52 dashes
- [ ] **L2** Widen overhead cables, conveyors, pipelines and bridges, and add `RACNSP01` to cables
- [ ] **L3** Correct the line colors, weights and dashes
- [ ] **L4** Use the area symbols on areas
- [ ] **L5** Correct the remaining fills and lines
- [ ] **L6** Draw fills before the lines and symbols of the same class
- [ ] **L7** Replace the four sprites that are not in the 4.0.3 catalogue, or trace their origin
- [ ] **L8** Use the default beacon symbol of each class when `BCNSHP` is missing. Done for `BCNSAW` and `BCNSPP` (D24); open for
  `BCNLAT`

### Guard tests and follow-up

- [ ] Test: every class with a centered symbol in Appendix B has a symbol layer that accepts polygons
- [ ] Test: symbols turned by `ORIENT` are aligned to the map (done, `bearings_are_turned_with_the_map`), and all others to the
  screen (M15)
- [ ] Measure how often the Critical and High cases occur in NOAA data, and adjust the ranking
- [ ] Render the fixed cases and compare them with the S-64 test pictures
- [ ] Update `testdata/` and the `conformance/` goldens; rebuild cached tiles and region archives
- [ ] Restore `docs/SOUNDING_DECLUTTER.md`, or remove the references to it
