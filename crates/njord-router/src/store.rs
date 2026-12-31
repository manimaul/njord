//! Reads the routing grid from its packs, through a cache of a fixed size.
//!
//! Searches share the cache, so a second route in the same waters reads nothing. Only prepared
//! chart data is kept, never a route or a position.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::cell::{MIN_LEVEL, TileId};
use crate::pack::{Pack, Tile, read_generation, root_of};

/// The routing grid of one directory.
pub struct Grid {
    dir: PathBuf,
    /// The most memory the cached tiles take, in bytes.
    capacity: usize,
    cache: Mutex<Cache>,
    hits: AtomicU64,
    misses: AtomicU64,
}

#[derive(Default)]
struct Cache {
    generation: Option<String>,
    /// Counts the generations seen, so that what was read under an older one is not kept.
    epoch: u64,
    packs: HashMap<TileId, Option<Arc<Pack>>>,
    /// The tiles, each with the time it was last asked for.
    tiles: HashMap<TileId, (Arc<Tile>, u64)>,
    bytes: usize,
    clock: u64,
}

/// What the cache holds and how often it answered, for the metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub bytes: usize,
    pub hits: u64,
    pub misses: u64,
}

impl Grid {
    /// The grid in `dir`, which need not exist yet, keeping up to `capacity` bytes of tiles.
    pub fn new(dir: impl Into<PathBuf>, capacity: usize) -> Grid {
        let dir = dir.into();
        let cache = Cache {
            generation: read_generation(&dir),
            ..Cache::default()
        };
        Grid {
            dir,
            capacity,
            cache: Mutex::new(cache),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Whether a grid has been built.
    pub fn is_built(&self) -> bool {
        self.lock().generation.is_some()
    }

    /// Forgets every tile when the grid has been rebuilt since the last call.
    ///
    /// Returns whether it had been.
    pub fn refresh(&self) -> bool {
        let generation = read_generation(&self.dir);
        let mut cache = self.lock();
        if cache.generation == generation {
            return false;
        }
        *cache = Cache {
            generation,
            epoch: cache.epoch + 1,
            ..Cache::default()
        };
        true
    }

    pub fn stats(&self) -> CacheStats {
        CacheStats {
            bytes: self.lock().bytes,
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cache> {
        // A poisoned cache holds whole entries still: each is inserted in one step.
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The most detailed tile that covers `id`: itself, or the closest one above it. `None` where
    /// there is no chart.
    ///
    /// # Errors
    ///
    /// A pack cannot be read.
    pub fn covering(&self, id: TileId) -> io::Result<Option<(TileId, Arc<Tile>)>> {
        for level in (MIN_LEVEL..=id.level).rev() {
            let ancestor = id.ancestor(level);
            if let Some(tile) = self.tile(ancestor)? {
                return Ok(Some((ancestor, tile)));
            }
        }
        Ok(None)
    }

    /// The tile `id` itself; `None` when no chart is detailed enough for it.
    ///
    /// # Errors
    ///
    /// The pack cannot be read.
    pub fn tile(&self, id: TileId) -> io::Result<Option<Arc<Tile>>> {
        let epoch = {
            let mut cache = self.lock();
            cache.clock += 1;
            let now = cache.clock;
            if let Some((tile, used)) = cache.tiles.get_mut(&id) {
                *used = now;
                self.hits.fetch_add(1, Ordering::Relaxed);
                return Ok(Some(tile.clone()));
            }
            cache.epoch
        };
        // Read without the lock, so a slow volume holds up only the search that needs the tile.
        let Some(pack) = self.pack(root_of(id), epoch)? else {
            return Ok(None);
        };
        let read = pack.read(id).or_else(|_| {
            // A network volume forgets a file that was replaced while it was open. The new one is
            // read instead.
            self.lock().packs.remove(&root_of(id));
            self.pack(root_of(id), epoch)?
                .map_or(Ok(None), |pack| pack.read(id))
        });
        let Some(tile) = read? else {
            return Ok(None);
        };
        self.misses.fetch_add(1, Ordering::Relaxed);
        let tile = Arc::new(tile);
        self.keep(id, tile.clone(), epoch);
        Ok(Some(tile))
    }

    fn pack(&self, root: TileId, epoch: u64) -> io::Result<Option<Arc<Pack>>> {
        if let Some(pack) = self.lock().packs.get(&root) {
            return Ok(pack.clone());
        }
        let pack = Pack::open(&self.dir, root)?.map(Arc::new);
        let mut cache = self.lock();
        if cache.epoch != epoch {
            return Ok(pack);
        }
        // Open files are few enough to keep, but not without a limit.
        if cache.packs.len() >= 512 {
            cache.packs.clear();
        }
        cache.packs.insert(root, pack.clone());
        Ok(pack)
    }

    fn keep(&self, id: TileId, tile: Arc<Tile>, epoch: u64) {
        let mut cache = self.lock();
        if cache.epoch != epoch {
            return;
        }
        let now = cache.clock;
        cache.bytes += tile.bytes();
        if let Some((old, _)) = cache.tiles.insert(id, (tile, now)) {
            cache.bytes -= old.bytes();
        }
        if cache.bytes <= self.capacity {
            return;
        }
        // Make room for a while, so that a full cache is not sorted for every tile.
        let mut ages: Vec<(u64, TileId)> = cache.tiles.iter().map(|(id, t)| (t.1, *id)).collect();
        ages.sort_unstable();
        for (_, id) in ages {
            if cache.bytes <= self.capacity / 4 * 3 {
                break;
            }
            if let Some((old, _)) = cache.tiles.remove(&id) {
                cache.bytes -= old.bytes();
            }
        }
    }
}
