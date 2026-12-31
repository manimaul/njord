//! S-57 cell ingest: unzip the claimed upload and install every `.000` cell in it.
//!
//! Each cell is read with GDAL (`njord-s57`) and installed as a chart row with its features, in
//! one transaction; progress goes through the status file. Afterwards the tile cache is cleared, the
//! lock released and the region export worker woken.
//!
//! - An unsafe zip entry aborts the extraction, and the upload is reported as a fatal `Error`.
//! - A chart and its features are one transaction ([`njord_db::ChartInstall`]), never retried,
//!   and counted only once committed. Whatever interrupts it, a killed process included, the
//!   chart it would have replaced stays as it was.
//! - An ingest stops, rolling its chart back, when the lock stops naming this instance (the
//!   operator's abort, `DELETE /v1/enc_save`).
//! - Every cell's fate is recorded in the change history (`docs/change_reports.md`) with the
//!   cause the zip's sidecar names ([`super::cause`]): a success inside the chart's transaction,
//!   so it commits with the chart; a failure afterwards, with the change measured from what the
//!   database then holds. Cells an abort never reached
//!   are not recorded.
//!
//! GDAL datasets are `Send` but not `Sync`, so a cell is read on the blocking pool one layer at a
//! time and handed back; the inserts in between are async. Up to `chartIngestWorkers` cells are
//! installed at once.
//!
//! A cell is opened twice: once to count its features for the progress total, and again when its
//! install runs. GDAL's S57 driver holds the whole cell's records in memory, and a file
//! descriptor, for as long as the dataset is open, so keeping every counted cell open until its
//! turn made the ingest's memory and open files scale with the archive (a 727-cell archive
//! exhausted a 256-descriptor limit). Now at most `chartIngestWorkers` cells are open at once,
//! at the cost of parsing each cell twice.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use futures_util::StreamExt;
use njord_db::NewChangeEvent;
use njord_model::{ChangeCause, ChangeKind, JsonObject, WsMsg};
use njord_s57::{GdalCell, S57Reader};

use super::Report;
use super::cause;
use super::zip::{self, ZipError};
use crate::state::AppState;

/// What every event of one upload shares: its cause and the zip it came from.
#[derive(Clone, Copy)]
pub(super) struct Upload<'a> {
    pub cause: ChangeCause,
    pub zip_file: &'a str,
}

impl Upload<'_> {
    /// Reads the claimed zip's sidecar.
    pub fn read<'a>(claim_dir: &Path, zip_file: &'a str) -> Upload<'a> {
        Upload {
            cause: cause::read_cause(claim_dir, zip_file),
            zip_file,
        }
    }

    /// Writes `event` to the change history on its own connection; a failure is logged.
    pub async fn record(self, state: &AppState, event: NewChangeEvent) {
        let event = event.from_zip(self.zip_file);
        if let Err(e) = state.db.record_change_event(&event).await {
            tracing::error!("{}: change event {}: {e}", event.name, event.outcome);
        }
    }

    /// Records a failed chart install when the chart's `before` is not known yet: it is looked
    /// up, and nothing has changed.
    pub async fn record_failure(self, state: &AppState, name: &str, message: &str) {
        let before = state.db.chart_feature_count(name).await.unwrap_or_default();
        let event = NewChangeEvent::install_failed(
            ChangeKind::Chart,
            name,
            before,
            before.unwrap_or(0),
            self.cause,
            message,
        );
        self.record(state, event).await;
    }
}

/// Ingests `<claim_dir>/<zip_file>`, which the worker claimed while it held the lock.
///
/// Does nothing when this instance does not hold the lock. The outcome, a completion report or a
/// fatal error, is written to the status file; failures are not returned.
pub async fn ingest(state: &AppState, claim_dir: &Path, zip_file: &str) {
    if !state.lock.still_acquired().await {
        tracing::info!("ingest noop {zip_file} - lock not acquired");
        return;
    }
    match ingest_internal(state, claim_dir, zip_file).await {
        Ok(mut report) => {
            tracing::info!("ingestion complete {zip_file}");
            cleanup(state, claim_dir).await;
            if !state.lock.still_acquired().await {
                report.abort();
            }
            state.status.write(&report.completion());
        }
        Err(e) => {
            tracing::error!("ingest {zip_file} failed: {e}");
            cleanup(state, claim_dir).await;
            state.status.write(&WsMsg::Error {
                is_fatal: true,
                message: e,
            });
        }
    }
    state.lock.try_clear();
    state.wake_region_worker();
}

/// Clears the tile cache and removes the claimed work directory.
async fn cleanup(state: &AppState, claim_dir: &Path) {
    tracing::info!("cleaning up resources");
    state.tile_cache.clear().await;
    if let Err(e) = tokio::fs::remove_dir_all(claim_dir).await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!("{}: {e}", claim_dir.display());
    }
}

async fn ingest_internal(
    state: &AppState,
    claim_dir: &Path,
    zip_file: &str,
) -> Result<Report, String> {
    tracing::info!("ingesting enc upload {zip_file}");
    let upload = Upload::read(claim_dir, zip_file);
    let files = unzip(state, claim_dir, zip_file).await?;
    let cells: Vec<PathBuf> = files
        .into_iter()
        .filter(|f| f.to_string_lossy().ends_with(".000"))
        .collect();

    // Each cell is opened, counted and closed again here; a cell that will not open is
    // remembered with its error and recorded in the install pass below, in order with the rest.
    tracing::info!("counting features");
    let mut counted: Vec<(String, PathBuf, Result<(), String>)> = Vec::with_capacity(cells.len());
    let mut total: u64 = 0;
    for path in cells {
        let name = file_name(&path);
        let to_open = path.clone();
        let result = tokio::task::spawn_blocking(move || {
            GdalCell::open(&to_open).map(|cell| cell.total_feature_count())
        })
        .await
        .map_err(|e| e.to_string())?;
        let opened = match result {
            Ok(count) => {
                total += count;
                Ok(())
            }
            Err(e) => {
                tracing::error!("{name}: {e}");
                Err(e.to_string())
            }
        };
        counted.push((name, path, opened));
    }
    tracing::info!("total feature count: {total}");
    let report = Arc::new(Mutex::new(Report::new(total as i64, counted.len() as i32)));
    state.status.write(&report.lock().unwrap().progress());

    tracing::info!("inserting data");
    let workers = state.config.chart_ingest_workers.max(1) as usize;
    futures_util::stream::iter(counted)
        .map(|(name, path, opened)| {
            let report = report.clone();
            async move {
                let reopened = match opened {
                    Ok(()) => tokio::task::spawn_blocking(move || GdalCell::open(&path))
                        .await
                        .expect("opening a cell does not panic")
                        .map_err(|e| e.to_string()),
                    Err(message) => Err(message),
                };
                match reopened {
                    Ok(cell) => install_cell(state, cell, &name, &report, upload).await,
                    Err(message) => {
                        report.lock().unwrap().fail_chart(&name, &message);
                        upload.record_failure(state, &name, &message).await;
                    }
                }
            }
        })
        .buffer_unordered(workers)
        .collect::<Vec<()>>()
        .await;
    let report = Arc::try_unwrap(report)
        .map_err(|_| "report still shared".to_owned())?
        .into_inner()
        .map_err(|e| e.to_string())?;
    Ok(report)
}

/// Extracts the upload with `Extracting` progress per entry and returns the files written.
///
/// A zip that cannot be read, or holds an unsafe entry, is the error reported for the upload.
pub(super) async fn unzip(
    state: &AppState,
    claim_dir: &Path,
    zip_file: &str,
) -> Result<Vec<PathBuf>, String> {
    state.status.write(&WsMsg::Extracting { progress: 0.0 });
    let zip_path = claim_dir.join(zip_file);
    if !zip_path.is_file() {
        return Err(format!(
            "chart dir file does not exist {}",
            zip_path.display()
        ));
    }
    let status = state.status.clone();
    let dir = claim_dir.to_path_buf();
    let result = tokio::task::spawn_blocking(move || {
        zip::extract(&zip_path, &dir, zip::skip_macosx, |done, total| {
            let progress = if total == 0 {
                1.0
            } else {
                done as f32 / total as f32
            };
            status.write(&WsMsg::Extracting { progress });
        })
    })
    .await
    .map_err(|e| e.to_string())?;
    let files = match result {
        Ok(files) => files,
        Err(ZipError::Unsafe(name)) => {
            return Err(format!("{zip_file} rejected: unsafe zip entry {name:?}"));
        }
        Err(e) => return Err(format!("{zip_file}: {e}")),
    };
    state.status.write(&WsMsg::Extracting { progress: 1.0 });
    Ok(files)
}

/// Installs one cell: its chart row (overwriting a chart of the same name) and every layer's
/// features, in one transaction. Failures are recorded on the report under the `.000` file name,
/// and every outcome in the change history.
async fn install_cell(
    state: &AppState,
    cell: GdalCell,
    name: &str,
    report: &Mutex<Report>,
    upload: Upload<'_>,
) {
    tracing::info!("inserting chart {name}");
    let (cell, insert) = tokio::task::spawn_blocking(move || {
        let insert = cell.chart_insert();
        (cell, insert)
    })
    .await
    .expect("chart_insert does not panic");
    let insert = match insert {
        Ok(insert) => insert,
        Err(e) => {
            report.lock().unwrap().fail_chart(name, &e.0);
            upload.record_failure(state, name, &e.0).await;
            return;
        }
    };
    let mut install = match state.db.begin_chart_install(&insert).await {
        Ok(install) => install,
        Err(e) => {
            tracing::error!("{name}: chart insert: {e}");
            report.lock().unwrap().fail_chart(name, "chart insert");
            upload
                .record_failure(state, &insert.name, &format!("chart insert: {e}"))
                .await;
            return;
        }
    };
    let chart_name = install.chart().name.clone();
    let before = install.before();
    // Called after the rollback, so `after` is what the database holds without this install.
    let record_failed = |message: String| {
        let chart_name = chart_name.clone();
        async move {
            let after = state
                .db
                .feature_count(&chart_name)
                .await
                .map_or(0, i64::from);
            let event = NewChangeEvent::install_failed(
                ChangeKind::Chart,
                &chart_name,
                before,
                after,
                upload.cause,
                &message,
            );
            upload.record(state, event).await;
        }
    };
    let mut cell = cell;
    let mut aborted = false;
    let mut failed: Option<String> = None;
    for layer in cell.inserted_layers() {
        if !state.lock.still_acquired().await {
            report.lock().unwrap().abort();
            aborted = true;
            break;
        }
        let (returned, layer, rows) = tokio::task::spawn_blocking(move || {
            let rows = read_layer(&cell, &layer);
            (cell, layer, rows)
        })
        .await
        .expect("reading a layer does not panic");
        cell = returned;
        // GDAL's layer for the objects it cannot name.
        if layer == "Generic" {
            tracing::warn!(
                "{name}: {} objects of a class S-57 does not define, drawn as question marks",
                rows.len()
            );
        } else if state.layers().get(&layer).is_none() {
            tracing::info!("{name}: {layer} has no symbology ({} objects)", rows.len());
        }
        for (props, wkb) in &rows {
            if let Err(e) = install.insert(&layer, props, wkb).await {
                tracing::error!("{name} {layer}: {e}");
                failed = Some(e.to_string());
                break;
            }
        }
        if failed.is_some() {
            break;
        }
        let mut r = report.lock().unwrap();
        r.add_pending(&chart_name, rows.len() as i64);
        state.status.write(&r.progress());
    }
    drop(cell);
    if aborted || failed.is_some() {
        report.lock().unwrap().drop_pending(&chart_name);
        if let Err(e) = install.rollback().await {
            tracing::warn!("{name}: rollback: {e}");
        }
        let message = match failed {
            Some(msg) => {
                report.lock().unwrap().fail_chart(name, &msg);
                msg
            }
            None => "aborted".to_owned(),
        };
        record_failed(message).await;
    } else {
        let event = NewChangeEvent::installed(
            ChangeKind::Chart,
            &chart_name,
            before,
            install.inserted() as i64,
            upload.cause,
        )
        .from_zip(upload.zip_file);
        let committed = match install.record(&event).await {
            Ok(_) => install.commit().await,
            Err(e) => {
                let _ = install.rollback().await;
                Err(e)
            }
        };
        let failure = {
            let mut r = report.lock().unwrap();
            match committed {
                Ok(count) => {
                    r.commit_pending(&chart_name, count as i64);
                    None
                }
                Err(e) => {
                    r.drop_pending(&chart_name);
                    r.fail_chart(name, &e.to_string());
                    Some(e.to_string())
                }
            }
        };
        if let Some(message) = failure {
            record_failed(message).await;
        }
    }
    let mut r = report.lock().unwrap();
    r.completed_chart();
    state.status.write(&r.progress());
}

/// The rows of one layer: `(props, wkb)` of every feature with a geometry, repaired with GDAL's
/// `makeValid` (a feature whose geometry cannot be repaired is skipped).
fn read_layer(cell: &GdalCell, layer: &str) -> Vec<(JsonObject, Vec<u8>)> {
    cell.features(layer)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| {
            f.geometry
                .and_then(|g| g.make_valid())
                .map(|g| (f.props, g.wkb()))
        })
        .collect()
}

pub(super) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}
