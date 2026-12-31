//! The automatic route search: from two positions and a vessel to a few routes a navigator could
//! use, over the charts Njord holds.
//!
//! The design is `docs/AUTO_ROUTE.md`. The parts, in the order the data takes:
//!
//! - [`cell`]: the levels, tiles and cells of the routing grid, and how a cell's values are coded.
//! - [`raster`]: draws chart objects into grid tiles. `njord-ingest` runs it (`njord-server`'s
//!   `routing_grid` module), because only that process reads the charts.
//! - [`pack`]: the files the grid is stored in, written by `njord-ingest` and read here.
//! - [`store`]: reads grid tiles through a cache of a fixed size.
//! - [`cost`]: what crossing a cell costs a given vessel, or that it cannot.
//! - [`astar`]: the cheapest path over cells.
//! - [`search`]: the whole search: different ways on the coarse grid, each refined on the fine one.
//! - [`service`]: `POST /v1/route`, its load limits and its metrics, with its [`config`].
//!
//! The grid holds charted depths and distances, not verdicts, so one grid serves every vessel.

pub mod astar;
pub mod cell;
pub mod config;
pub mod cost;
pub mod pack;
pub mod raster;
pub mod search;
pub mod service;
pub mod store;
