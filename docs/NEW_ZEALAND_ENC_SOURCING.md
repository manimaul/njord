# Sourcing New Zealand S-57 charts (LINZ)

Investigated 2026-11-29. The question: can Njord download New Zealand's S-57 Electronic
Navigational Charts (ENCs) from the NZ ENC Service (https://encservice.linz.govt.nz/), serve them
as an unrestricted chart region, and keep them current with a nightly job the way `njord-enc-cron`
does for NOAA ([NOAA_ENC_UPDATE_CRON.md](NOAA_ENC_UPDATE_CRON.md))? The same question was asked of
[Brazil](BRAZIL_ENC_SOURCING.md) and [Argentina](ARGENTINA_ENC_SOURCING.md).

## Answer

**The ENCs are free and downloadable, and still not usable.** "Free" here means free to a mariner's
own navigation system, not free to redistribute.

1. **Download.** Yes: the service publishes the whole folio as two zip files at public URLs, no
   login needed. But the cells are S-63 encrypted, and a cell permit is issued only against the
   S-63 user permit of a registered navigation system. Njord is not one and cannot decrypt them.
2. **Licensing.** No. The NZ ENC User Licence forbids giving copies to anyone else, forbids any
   adaptation and names decrypting specifically. New Zealand's producer code (`DSID_AGEN` 320)
   must stay out of `unRestrictedProducers`, so every `NZ` cell is a restricted chart under
   [CHART_ACCESS_CONTROL.md](CHART_ACCESS_CONTROL.md).
3. **Automation.** The download would automate easily: stable URLs, a plain-text product list, an
   update every week or two. It would fetch data Njord may not open.

**There are two licensed routes to the S-57**, both royalty-bearing: a licence agreement directly
with LINZ, or IC-ENC's Electronic Chart Data (ECD) Service, where New Zealand is the folio `NZF1`.
Either makes a restricted, licensed region.

**There is one genuinely open source**, and it is the only one that could feed an unrestricted
region: LINZ publishes vector layers derived from its ENCs under Creative Commons Attribution 4.0.
It is stale and marked not for navigation
([The open alternative](#the-open-alternative-linz-data-service-chart-vector-data)).

## Who publishes what

| Body | Role |
|---|---|
| NZHA, the New Zealand Hydrographic Authority | Part of Toitū Te Whenua Land Information New Zealand (LINZ). The only authority that publishes official charts of the New Zealand charting area. IHO producer code `NZ`, `DSID_AGEN` 320 ([`IHO_ProducerCode.pdf`](reference_material/s52_s57_spec/IHO_ProducerCode.pdf)) |
| NZ ENC Service | LINZ's own free distribution of its ENCs to mariners, S-63 encrypted |
| IC-ENC | The Regional ENC Coordinating Centre New Zealand belongs to; also distributes the `NZ` cells through its resellers (AVCS and others) and its ECD Service |
| LINZ Data Service (LDS) | LINZ's open data portal, `data.linz.govt.nz` |

## Findings

### The ENC Service: free, public, encrypted

"The New Zealand Hydrographic Authority provides free of charge Electronic Navigational Charts
(ENCs) for Mariners. Covering New Zealand, the South West Pacific and Antarctica" [1]. It is a
registration service: a user supplies each navigation system's S-63 user permit, chooses from
eight data packs (`NZ01` North Island to `NZ08` Ross Dependency), and within 3 to 5 days receives
cell permits, valid for a renewable 12 months [2].

The data itself needs no account. The download page links two files [3]:

```
https://encservice.linz.govt.nz/sites/default/files/packs/NZENC WK2026-27 BASE.zip        83 MB
https://encservice.linz.govt.nz/sites/default/files/packs/NZENC WK2026-48 CUMULATIVE.zip  5.5 MB
```

Both answer HTTP 200 to `curl`. What makes them useless without a permit: "NZ ENCs are encrypted
using the IHO S-63 data protection scheme and is intended for use only in systems that are capable
of decrypting such data" [4]. A cell permit carries the cell's key encrypted for one device, and
decrypting it takes that device's hardware ID, which the manufacturer holds under its agreement
with the IHO. Njord has neither a user permit nor a manufacturer key, and the licence rules out
acquiring the plaintext that way in any case.

### Licensing: a user licence, not an open one

The service's terms are the NZ ENC User Licence, "a legal agreement between you and the New
Zealand government" that binds anyone using NZ ENC "whether you have received NZ ENC through the
NZ ENC Service operated by LINZ or from a third-party provider" [4]:

- 2.1 "LINZ gives you permission to use and display NZ ENC on a navigation system".
- 2.2 "you must not provide copies of NZ ENC to anyone else or share it outside of your
  organisation."
- 2.3 "You must not make an 'adaptation' of NZ ENC. This includes not tampering with, decrypting,
  decompiling, disassembling, reverse-engineering or otherwise altering NZ ENC files."
- 2.4 "LINZ retains all intellectual property rights in NZ ENC. NZ ENC is subject to copyright."

Serving tiles made from the cells is an adaptation given to others; all three clauses refuse it.

LINZ's general copyright statement is the opposite, Crown copyright licensed CC BY 4.0 "unless
otherwise specified" [5]. The ENCs are where it is otherwise specified, and LINZ says how the S-57
is licensed for reuse [6]:

> LINZ electronic chart data, including New Zealand S-57 data, can be accessed by distribution
> partners to create navigational tools for recreational mariners. S-57 data is provided under a
> licence agreement, and fees will be applied through a royalty-based licensing model.

### Automation: easy, and beside the point

| | NOAA | New Zealand (NZ ENC Service) |
|---|---|---|
| Public catalog | `ENCProdCat_19115.xml` | `ENC_ROOT/PRODUCTS.TXT` and `CATALOG.031` inside each pack, unencrypted: every cell with its edition, update and bounds |
| Download | One zip per cell | Two zips for the whole folio: a base (January and July) and one cumulative update holding everything since the base |
| Access for scripts | Open | Open: no login for the packs, no bot challenge, `robots.txt` does not disallow them |
| File name | Fixed | Changes with each release (`WK<year>-<week>`), so a job reads the download page for the current links |
| Update cadence | Continuous; nightly diff | The terms say fortnightly, aligned with Notices to Mariners; the home page says "now providing weekly ENC updates". The current update is dated 2026-11-27 |
| Cell format | Plain S-57 | S-63 encrypted |

The update pack of 2026-11-27 lists 335 cells: 274 `NZ`, and 61 for the Pacific states LINZ charts
for (22 `CK` Cook Islands, 18 `TO` Tonga, 13 `WS` Samoa, 4 `NU` Niue, 4 `TK` Tokelau). A nightly
poll would be wasted against a weekly release, and nothing downstream of the download is
permitted.

### The licensed routes

**Direct with LINZ.** The licence agreement quoted above, by email to `hydro@linz.govt.nz`. No
terms, price or delivery mechanism are published.

**IC-ENC's ECD Service.** LINZ points to it: "New Zealand S-57 data is also available through the
IC-ENC service ... access and use of the data will be subject to IC-ENC's distribution partner
process and licensing requirements" [6]. IC-ENC's guidance notes v19.0 list `New Zealand | NZ | New
Zealand - Whole | NZF1` as actively participating, added in December 2024 [7]. The service and its
obligations are set against Njord in
[BRAZIL_ENC_SOURCING.md](BRAZIL_ENC_SOURCING.md#the-licensed-route-ic-encs-ecd-service):
unencrypted S-57 as a weekly exchange set over FTP, conversion to the partner's own format, annual
subscriptions with access control, a device limit, sales reported per folio, a prescribed EULA.

Specific to New Zealand:

- **The Pacific cells are separate folios.** The free service bundles them as pack `NZ07`; the ECD
  Service lists `CKF1`, `NUF1`, `TKF1`, `TOF1` and `WSF1` beside `NZF1`, each with its own price.
- **A disclaimer to carry**: "Products derived from NZ S-57 data do not replace official navigation
  products and are not endorsed or guaranteed by LINZ" [6]. IC-ENC's Schedule 2 lists no
  New Zealand notice as of v19.0.
- **The competition is free.** Any mariner with an S-63 capable plotter gets the official charts
  from LINZ at no cost, so a paid New Zealand region sells convenience, not access.

### The open alternative: LINZ Data Service chart vector data

LDS publishes "chart vector data" that "is based on official Electronic Navigational Charts (ENCs)
published by Toitū Te Whenua", converted to shapefile layers: one layer per S-57 object class per
scale band, such as "Depth area polygon (Hydro, 1:4k - 1:22k)" (`DEPARE`, 13,460 features, with
`drval1`, `drval2`, `scamin` and the other S-57 attributes as columns) [8][9].

- **License**: Creative Commons Attribution 4.0 International. "You may use this work for
  commercial purposes"; "You must attribute the creator in your own works" [9]. This is the only
  New Zealand chart data that could go in an unrestricted region.
- **Not for navigation**: "THIS DATA DOES NOT REPLACE NAUTICAL CHARTS AND MUST NOT BE USED FOR
  NAVIGATION" [9]; "Data from LDS should not be used for navigation" [8].
- **Stale**: "As at May 2024, Chart Geotiffs and Chart Vector Data updates in LDS have paused while
  improvement to the process are made" [8]. The depth area layer was last updated 2023-04-13. It
  carries no Notices to Mariners corrections even when current.
- **Lossy**: "due to the translation process, some characteristics of the data may not convert
  correctly to shapefile format" [8].
- **Not S-57**: there is no cell file and no `DSID`. Njord's ingest keys a chart on its cell
  and takes its producer from `DSID_AGEN`; with none, a chart is restricted. Ingesting these
  layers means a new path that reassembles layers into synthetic charts and assigns a producer.

LDS also has georeferenced chart images (GeoTIFF) under the same license and the same pause; Njord
does not ingest raster charts.

## Recommendation

1. Do not add 320 to `unRestrictedProducers`. Do not build a job against the ENC Service packs:
   the data cannot be decrypted, and the licence forbids what Njord would do with it.
2. If New Zealand is wanted with current data, take `NZF1` under the IC-ENC ECD Service contract
   with the other folios, or ask LINZ for its direct agreement and compare the two. One restricted
   region, sold as its own product. The update job is the shared weekly exchange-set fetch
   sketched for Brazil.
3. Treat the LDS layers as a possible free, clearly labeled "not for navigation" region only if
   LINZ resumes updating them. Three-year-old depths in a navigation app are a liability, and the
   ingest work is new. Worth one email to `hydro@linz.govt.nz` asking whether and when the updates
   return.

## Open questions

For LINZ (`hydro@linz.govt.nz`):

- The terms and royalty of the direct S-57 licence agreement, how the data is delivered and how
  often, and whether it differs from the IC-ENC route.
- Whether LDS chart vector updates will resume, and at what cadence.

For IC-ENC: the `NZF1` wholesale price, and the questions already listed for Brazil.

## Limits of this investigation

- The pack was downloaded and its file list and `PRODUCTS.TXT` read; no cell was opened.
- The LDS layer's "Services and APIs" and history tabs were not read, so whether a WFS or changeset
  API exists is unknown. Only one layer's license was read; the others are assumed to match.
- The LDS pause is as LINZ's page states it; the page gives no date for its own last revision.
- Neither licensed route publishes a price.
- This is a reading of published terms, not legal advice.

## Sources

1. NZ ENC Service, home and About ENCs: https://encservice.linz.govt.nz/,
   https://encservice.linz.govt.nz/about
2. NZ ENC Service, How to get started: https://encservice.linz.govt.nz/registration
3. NZ ENC Service, Download charts: https://encservice.linz.govt.nz/download
4. NZ ENC Service, Terms & Conditions (the readme file and NZ ENC User Licence):
   https://encservice.linz.govt.nz/terms-and-conditions
5. LINZ, Copyright: https://www.linz.govt.nz/copyright
6. LINZ, Where to find charts, "Access to chart data" (last updated 2026-09-01):
   https://www.linz.govt.nz/products-services/charts/where-find-charts
7. IC-ENC, *Electronic Chart Data (ECD) Service Licensing Guidance Notes* v19.0:
   https://www.ic-enc.org/s/DP-ECD-Service-Guidance-Notes-v190-March-2026-r3bg.pdf
8. LINZ, Hydrographic data:
   https://www.linz.govt.nz/products-services/data/types-linz-data/hydrographic-data
9. LINZ Data Service, Depth area polygon (Hydro, 1:4k - 1:22k):
   https://data.linz.govt.nz/layer/50671
