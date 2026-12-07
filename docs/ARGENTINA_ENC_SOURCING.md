# Sourcing Argentine S-57 charts (Servicio de Hidrografía Naval)

Investigated 2026-11-29. The question: can Njord download Argentina's S-57 Electronic Navigational
Charts (ENCs) from https://www.hidro.gov.ar/, serve them as an unrestricted chart region, and keep
them current with a nightly job the way `njord-enc-cron` does for NOAA
([NOAA_ENC_UPDATE_CRON.md](NOAA_ENC_UPDATE_CRON.md))? The same question for Brazil is
[BRAZIL_ENC_SOURCING.md](BRAZIL_ENC_SOURCING.md); the answer has the same shape.

## Answer

**No on all three counts, for the official ENCs.**

1. **Download.** The Servicio de Hidrografía Naval (SHN) publishes the list of its ENCs but not the
   cells. It sells none itself; they are distributed only through IC-ENC's resellers.
2. **Licensing.** They are rights-reserved, royalty-bearing data. Argentina's producer code
   (`DSID_AGEN` 1) must stay out of `unRestrictedProducers`, so every `AR` cell is a restricted
   chart under [CHART_ACCESS_CONTROL.md](CHART_ACCESS_CONTROL.md).
3. **Automation.** The data cannot be fetched, so there is nothing to automate. The list of cells
   and editions can be: `hidro.gov.ar` serves it as plain HTML to any client.

**The licensed route is the one found for Brazil.** Argentina takes part in IC-ENC's Electronic
Chart Data (ECD) Service as one national folio, `ARF1`: Distribution Partners receive unencrypted
S-57 weekly, convert it to their own format and sell it to non-ECDIS users by subscription. That is
a restricted, licensed region in Njord's terms.

The one S-57 download on the site, an electronic sketch of the Río Uruguay, is not an official ENC
and is not worth a region ([What the site does offer](#what-the-site-does-offer)).

## Who publishes what

| Body | Role |
|---|---|
| SHN, Servicio de Hidrografía Naval | Argentina's hydrographic office, under the Ministry of Defense. IHO producer code `AR`, `DSID_AGEN` 1 ([`IHO_ProducerCode.pdf`](reference_material/s52_s57_spec/IHO_ProducerCode.pdf)). A "miembro permanente" of IC-ENC |
| IC-ENC | The Regional ENC Coordinating Centre that validates and distributes SHN's ENCs, operated by the UK Hydrographic Office |
| Chart Patagonia S.R.L., GRC Solutions S.R.L. | The Value Added Resellers' representatives in Argentina that SHN names [2] |

## Findings

### The ENCs are listed, not downloadable

SHN's sales page: "El Servicio de Hidrografía Naval no vende Cartas de Navegación
Electrónica/Electronic Nautical Chart (ENC) en su sede central. Las mismas pueden ser adquiridas a
través de los Revendedores de Valor Agregado (VAR)" (SHN does not sell ENCs at its headquarters.
They can be acquired through the Value Added Resellers) [1]. The resellers page: "Las Cartas
Náuticas Electrónicas ENC S-57 pueden adquirirse desde Enero de 2006 a través de los Revendedores
de Valor Agregado (VARs) acreditados por el Centro Internacional de Cartas de Navegación
Electrónica (IC-ENC), del cual el Servicio de Hidrografía Naval es miembro permanente" (ENC S-57
charts can be acquired since January 2006 through the VARs accredited by IC-ENC, of which SHN is a
permanent member) [2].

The ENC list page ends "Ventas en: www.ic-enc.org/distribution" and links no cell file [3]. The
VARs sell S-63 encrypted cells for ECDIS. An S-63 permit licenses one installation to decrypt a
cell and grants no right to re-serve it, so buying cells from a VAR is not a route for Njord.

The catalog is 129 cells on 2026-11-29, by navigational purpose (the third character of the cell
name): 9 general, 15 coastal, 83 approach, 21 harbor, 1 berthing. It covers the Río de la Plata,
the Paraná and Uruguay rivers, the Atlantic coast to Tierra del Fuego, and Antarctic cells (Islas
Orcadas del Sur, Archipiélago de Palmer).

### Licensing: not public domain

NOAA dedicates its ENCs to the public domain, which is why producer 550 is unrestricted. Nothing
comparable exists for SHN:

- Every page of the site carries "© Copyright - Todos los Derechos Reservados - Servicio de
  Hidrografía Naval".
- The site's open data page (Datos Abiertos) lists nine datasets: lighthouses, tide tables,
  current tables, hourly tide heights, tide and wave forecasts, tide stations, sun and moon times.
  No chart or ENC is among them [4].
- The ENCs are sold. Under the ECD Service "each HO will set a wholesale price which is valid for
  its folio(s)", and IC-ENC collects it and reports sales to each member quarterly [5].
- SHN disowns material from outside its channels: "no se responsabiliza de las cartas y/o
  publicaciones que no hayan sido adquiridas en su sede central o por intermedio de sus agentes de
  venta autorizados" (takes no responsibility for charts or publications not acquired at its
  headquarters or through its authorized sales agents) [1].

No source found describes any Argentine ENC as free or open data.

### Automation: a catalog without the data

| | NOAA | Argentina (SHN) |
|---|---|---|
| Public catalog | `ENCProdCat_19115.xml` | An HTML table at `nautica/CartasNauticas.asp?op=7`: cell, title, edition, edition date, last update number, last update date, scale. No XML, CSV or JSON form |
| Per-cell download | `https://charts.noaa.gov/ENCs/<CELL>.zip` | None |
| Access for scripts | Open | Open: IIS, no bot challenge, no `robots.txt` (404), HTTP 200 to `curl` |
| Update cadence | Continuous; nightly diff | Updates dated through 2026-11-26 in the list; data reaches licensed partners weekly |

The list is enough to tell which cells changed. Its edition, update number and update date map
onto `DSID_EDTN`, `DSID_UPDN` and `DSID_UADT`; it has no issue date, so it does not yield Njord's
`UPDN:UADT:ISDT` revision key as NOAA's catalog does. That only matters as a cross-check on a
licensed feed: there is no file to fetch after the diff.

### The licensed route: IC-ENC's ECD Service

IC-ENC's *ECD Service Licensing Guidance Notes* v19.0 [5] list Argentina in Annex A as actively
participating, `Argentina | AR | Argentina - Whole | ARF1`, and in Annex B as agreed. The service,
what a Distribution Partner receives, and the obligations set against what Njord and MX Mariner do
today are in
[BRAZIL_ENC_SOURCING.md](BRAZIL_ENC_SOURCING.md#the-licensed-route-ic-encs-ecd-service); they are
the same contract. In short: unencrypted S-57 as a weekly exchange set over FTP, conversion to the
partner's own format, annual subscriptions with access control, a device limit per user, data no
more than seven days behind, sales reported per folio, and a prescribed EULA.

What is specific to Argentina:

- **A mandatory EULA notice** (Schedule 2, 4.1): "The Naval Hydrography Service (SHN) of Argentina
  provides the nautical data contained in its own cartography, but the products that distributors
  develop with them have not been validated in accordance with article 11 of law 1922 [*sic*; the
  Spanish text reads "ley 19922"], so they must not be considered as official nautical publications
  of SHN – Argentina." It is given in Spanish too. Brazil has no such notice.
- **The Ley de la Carta.** Ley 22.963 requires prior approval by the Instituto Geográfico Nacional
  of any publication depicting Argentine territory that is published or distributed in Argentina
  (arts. 16, 18), and makes an unapproved one illegal (art. 23) [6]. Resolución 11/2018 of the
  Ministry of Defense excludes "la cartografía náutica electrónica confeccionada sobre la base de
  las normas establecidas por la Organización Hidrográfica Internacional y que sea incorporada al
  instrumental náutico" (electronic nautical cartography made to IHO standards and incorporated
  into nautical equipment) [7]. Whether tiles in a phone app count as that is a question for SHN
  or counsel before selling in Argentina.
- **Overlap with another producer.** `ARF1` includes Antarctic and sub-Antarctic cells (South
  Orkney, Palmer Archipelago; the folio map also shows cells at South Georgia). UKHO charts some
  of the same waters, so a region holding both folios shows two producers' charts of one area, and
  a tile there may owe fees to both.

Not in the public documents: the `ARF1` wholesale price, and any application or minimum fee.

### What the site does offer

- **Croquis Electrónico del Río Uruguay (CR.3)**: 21 sheets covering km 0 to km 350, one zip per
  sheet at `nautica/CARTAS/ENC/CR3/LAMINA_<n>_ED2018.ZIP`, each holding a single S-57 `.000`. The
  page says it "NO reemplaza al croquis de papel" and "Si bien está confeccionado bajo el estándar
  S-57, NO debe ser considerado como ENC Oficial del Estado Argentino (AR)" (although made to the
  S-57 standard, it must NOT be considered an official ENC of the Argentine State) [8]. Sheet 1
  reads with GDAL: `DSID_DSNM` `lamina 01.000`, `DSID_AGEN` 65534 (not SHN's code), issued
  2013-06-17, compilation scale 1:100,000, no updates, zip last modified 2020. No license is
  stated beyond the site's all-rights-reserved footer. Static, unofficial, one river, and with
  that producer code Njord would hold it as restricted anyway.
- **No raster charts.** Unlike Brazil, the site offers no BSB or other chart images for download.
  The download page holds publications and tools: the chart catalog (PDF), a digital list of
  lights, the nautical almanac supplement, an ephemeris program, the EEZ limit as SHP and KMZ.
- **The geoportal** (`geoportal.shn.gob.ar`) displays the ENC coverage and notices in a browser
  map. It is a viewer, a JavaScript application; its services were not examined, and a viewer is
  not a grant to copy what it draws.

## Recommendation

1. Do not add 1 to `unRestrictedProducers`, and do not ingest `AR` cells from any source into
   staging or production before a Distribution Partner contract covers them.
2. If Argentina is wanted, take `ARF1` under the same IC-ENC ECD Service contract as any other
   folio: one restricted region, sold as its own product so sales can be reported per folio, with
   the SHN notice in the EULA.
3. The update job is the one sketched for Brazil: fetch IC-ENC's weekly exchange set with partner
   credentials, verify it, drop it in `save/`. One job serves every folio in the contract. SHN's
   HTML list can check that nothing was missed.
4. Skip CR.3.

## Open questions

For IC-ENC:

- The `ARF1` wholesale price, and the questions already listed for Brazil (monthly plans, one
  subscription spanning folios, the device limit, online tiles as part of "the Service").
- How overlapping coverage from two members' folios is reported.

For SHN (`shn@hidro.gov.ar`, `ventas@hidro.gov.ar`):

- Whether a phone or tablet app is "instrumental náutico" under Resolución 11/2018, or needs
  Instituto Geográfico Nacional approval to be distributed in Argentina.

## Limits of this investigation

- **Ley 19.922 (the Ley Hidrográfica) was not read.** Both official copies failed to load. That
  its article 11 concerns SHN's validation of nautical publications is inferred from the EULA
  notice in IC-ENC's guidance notes.
- Resolución 11/2018 was read from a third-party copy of the Boletín Oficial text, and whether it
  is still in force was not checked.
- IC-ENC's Distribution Partner Agreement itself was not available; the obligations are from the
  guidance notes, which summarize it.
- Argentina's IHO national reports returned 404 and were not read.
- This is a reading of published terms, not legal advice.

## Sources

1. SHN, Ventas: https://www.hidro.gov.ar/ventas/ventas.asp
2. SHN, Revendedores de Valor Agregado: https://www.hidro.gov.ar/ventas/ventas.asp?op=5
3. SHN, Listado de Cartas Electrónicas de Navegación:
   https://www.hidro.gov.ar/nautica/CartasNauticas.asp?op=7
4. SHN, Datos Abiertos: https://www.hidro.gov.ar/DA/DatosAbiertos.asp
5. IC-ENC, *Electronic Chart Data (ECD) Service Licensing Guidance Notes* v19.0:
   https://www.ic-enc.org/s/DP-ECD-Service-Guidance-Notes-v190-March-2026-r3bg.pdf (linked from
   https://www.ic-enc.org/join-as-a-dp)
6. Ley 22.963, Ley de la Carta: https://www.argentina.gob.ar/normativa/nacional/norma-153537/texto
7. Resolución 11/2018, Ministerio de Defensa (B.O. 2018-10-16), third-party copy:
   https://www.cda.org.ar/detalle_normativa.php?id=949
8. SHN, Croquis Electrónico del Río Uruguay (CR.3):
   https://www.hidro.gov.ar/nautica/CartasNauticas.asp?op=8
