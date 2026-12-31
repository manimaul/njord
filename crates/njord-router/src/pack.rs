//! The files of the routing grid.
//!
//! The grid directory (`<chartTempData>/routing`) holds one *pack* per root tile, a file named
//! `<level>-<x>-<y>.nrg`, and a file `generation` whose text changes whenever a pack has changed.
//! A pack holds every grid tile below its root down to the next root level: a level 10 root holds
//! levels 10 to 14, and a level 6 root, which is coarser than any tile, levels 8 and 9.
//!
//! A pack is written beside its final name and renamed over it, so a reader sees the old file or
//! the new one, never a mixture.
//!
//! # Layout
//!
//! All integers are little endian. `NRG1`, the number of tiles (`u32`), then per tile its level
//! (`u8`), `x` and `y` (`i32`), offset (`u64`) and length (`u32`), then the tiles. A tile is its
//! planes in the order of [`Tile::planes`], each either `0` and the one value every cell has, or
//! `1`, a length (`u32`) and the deflated cells, row by row from the northwest corner.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

use crate::cell::{
    MIN_LEVEL, NO_HAZARD, NO_LIMIT, NO_OVERHEAD, TILE_AREA, TILE_CELLS, TileId, UNKNOWN, to_cells,
};

/// The root level of the packs of the fine levels, 10 to 14.
pub const FINE_ROOT: u8 = 10;
/// The root level of the packs of the coarse levels, 8 and 9.
pub const COARSE_ROOT: u8 = 6;

const MAGIC: &[u8; 4] = b"NRG2";
const ENTRY_BYTES: usize = 21;
/// More tiles than any pack holds (341), to refuse a damaged file before reading it.
const MAX_TILES: usize = 4096;

/// One value per cell of a tile. Most planes of most tiles hold a single value, and are kept as it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plane {
    /// Every cell has this value.
    Same(u8),
    /// The cells, row by row from the northwest corner.
    Cells(Box<[u8]>),
}

impl Plane {
    /// The plane holding `cells`, which are [`TILE_AREA`] many.
    pub fn from_cells(cells: Vec<u8>) -> Plane {
        debug_assert_eq!(cells.len(), TILE_AREA);
        if cells.iter().all(|&c| c == cells[0]) {
            Plane::Same(cells[0])
        } else {
            Plane::Cells(cells.into_boxed_slice())
        }
    }

    /// The value of cell `index`, counted row by row.
    #[inline]
    pub fn get(&self, index: usize) -> u8 {
        match self {
            Plane::Same(value) => *value,
            Plane::Cells(cells) => cells[index],
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Plane::Same(_) => 0,
            Plane::Cells(cells) => cells.len(),
        }
    }
}

/// A tile of the routing grid: what the best chart says about each cell.
///
/// In a tile that summarizes finer ones, a cell answers for the four cells it covers, as each plane
/// says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The shallowest charted depth anywhere in the cell ([`crate::cell::depth_code`]).
    pub depth: Plane,
    /// The depth of the best way through the cell: the greatest, over the finest cells in it, of
    /// the depth there with hazards counted. The coarse search reads it, so that a channel narrower
    /// than a coarse cell is not closed by its banks.
    pub best: Plane,
    /// The greatest depth there may be anywhere the cell is shallowest: the deep end of the depth
    /// area's range where a large scale chart says it, and [`crate::cell::NO_LIMIT`] elsewhere.
    /// Water that is too shallow even by this is certainly too shallow.
    pub deepest: Plane,
    /// The greatest [`deepest`](Self::deepest), with hazards counted where they are and not in
    /// their standoff, over the finest cells in the cell: whether there may be a way through, as [`best`](Self::best) says whether there is one.
    pub best_deepest: Plane,
    /// The least depth over a hazard whose standoff reaches into the cell.
    pub hazard: Plane,
    /// The distance to land, in quarters of a cell, up to
    /// [`crate::raster::PAD`] cells.
    pub land: Plane,
    /// The least clearance under what crosses over the cell ([`crate::cell::overhead_code`]).
    pub overhead: Plane,
    /// The areas the cell lies in ([`crate::cell::flag`]); of finer cells, the ones at least two of
    /// the four lie in, and [`crate::cell::flag::HAZARD`] when any of them has it.
    pub flags: Plane,
    /// The distance to the edge of the channel the cell lies in, in quarters of a cell. 0 outside
    /// a channel.
    pub edge: Plane,
}

impl Tile {
    /// A tile without any chart.
    pub fn uncharted() -> Tile {
        Tile {
            depth: Plane::Same(UNKNOWN),
            best: Plane::Same(UNKNOWN),
            deepest: Plane::Same(NO_LIMIT),
            best_deepest: Plane::Same(NO_LIMIT),
            hazard: Plane::Same(NO_HAZARD),
            land: Plane::Same((crate::raster::PAD * 4) as u8),
            overhead: Plane::Same(NO_OVERHEAD),
            flags: Plane::Same(0),
            edge: Plane::Same(0),
        }
    }

    /// The planes in the order they are stored in.
    pub fn planes(&self) -> [&Plane; 9] {
        [
            &self.depth,
            &self.best,
            &self.deepest,
            &self.best_deepest,
            &self.hazard,
            &self.land,
            &self.overhead,
            &self.flags,
            &self.edge,
        ]
    }

    fn from_planes(planes: [Plane; 9]) -> Tile {
        let [
            depth,
            best,
            deepest,
            best_deepest,
            hazard,
            land,
            overhead,
            flags,
            edge,
        ] = planes;
        Tile {
            depth,
            best,
            deepest,
            best_deepest,
            hazard,
            land,
            overhead,
            flags,
            edge,
        }
    }

    /// The memory the tile takes, in bytes.
    pub fn bytes(&self) -> usize {
        size_of::<Tile>() + self.planes().iter().map(|p| p.bytes()).sum::<usize>()
    }

    /// The tile as a pack stores it.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for plane in self.planes() {
            match plane {
                Plane::Same(value) => out.extend([0, *value]),
                Plane::Cells(cells) => {
                    let mut deflated = DeflateEncoder::new(Vec::new(), Compression::default());
                    let deflated = deflated
                        .write_all(cells)
                        .and_then(|()| deflated.finish())
                        .expect("writing to memory does not fail");
                    out.push(1);
                    out.extend((deflated.len() as u32).to_le_bytes());
                    out.extend(deflated);
                }
            }
        }
        out
    }

    /// Reads a tile that [`encode`](Self::encode) wrote.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidData`] or an unexpected end when `bytes` are not one.
    pub fn decode(mut bytes: &[u8]) -> io::Result<Tile> {
        let mut planes = [const { Plane::Same(0) }; 9];
        for plane in &mut planes {
            *plane = match take::<1>(&mut bytes)? {
                [0] => Plane::Same(take::<1>(&mut bytes)?[0]),
                [1] => {
                    let length = u32::from_le_bytes(take(&mut bytes)?) as usize;
                    let deflated = bytes
                        .get(..length)
                        .ok_or_else(|| invalid("a short plane"))?;
                    bytes = &bytes[length..];
                    let mut cells = vec![0; TILE_AREA];
                    DeflateDecoder::new(deflated).read_exact(&mut cells)?;
                    Plane::Cells(cells.into_boxed_slice())
                }
                _ => return Err(invalid("an unknown plane")),
            };
        }
        Ok(Tile::from_planes(planes))
    }
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("routing grid: {what}"))
}

fn take<const N: usize>(bytes: &mut &[u8]) -> io::Result<[u8; N]> {
    let mut out = [0; N];
    bytes.read_exact(&mut out)?;
    Ok(out)
}

/// The root tile of the pack that holds `tile`.
pub fn root_of(tile: TileId) -> TileId {
    tile.ancestor(if tile.level >= FINE_ROOT {
        FINE_ROOT
    } else {
        COARSE_ROOT
    })
}

/// The file of the pack with root `root`.
pub fn pack_path(dir: &Path, root: TileId) -> PathBuf {
    dir.join(format!("{}-{}-{}.nrg", root.level, root.x, root.y))
}

/// The roots of the packs in `dir`, in no particular order. A missing directory has none.
///
/// # Errors
///
/// The directory cannot be read.
pub fn list_packs(dir: &Path) -> io::Result<Vec<TileId>> {
    let entries = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut roots = Vec::new();
    for entry in entries {
        let name = entry?.file_name();
        let numbers: Option<Vec<i32>> = name
            .to_string_lossy()
            .strip_suffix(".nrg")
            .map(|stem| stem.split('-').map_while(|n| n.parse().ok()).collect());
        if let Some([level, x, y]) = numbers.as_deref()
            && let Ok(level) = u8::try_from(*level)
        {
            roots.push(TileId::new(level, *x, *y));
        }
    }
    Ok(roots)
}

/// Writes the pack with root `root` from its encoded tiles ([`Tile::encode`]), or removes it when
/// there are none.
///
/// # Errors
///
/// A file operation failed; the pack is then as it was.
pub fn write_pack(dir: &Path, root: TileId, tiles: &[(TileId, Vec<u8>)]) -> io::Result<()> {
    let path = pack_path(dir, root);
    if tiles.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        };
    }
    let mut out = Vec::new();
    out.extend(MAGIC);
    out.extend((tiles.len() as u32).to_le_bytes());
    let mut offset = (out.len() + tiles.len() * ENTRY_BYTES) as u64;
    for (id, bytes) in tiles {
        out.push(id.level);
        out.extend(id.x.to_le_bytes());
        out.extend(id.y.to_le_bytes());
        out.extend(offset.to_le_bytes());
        out.extend((bytes.len() as u32).to_le_bytes());
        offset += bytes.len() as u64;
    }
    for (_, bytes) in tiles {
        out.extend(bytes);
    }
    replace(&path, &out)
}

/// Writes `bytes` beside `path` and renames the file over it.
///
/// # Errors
///
/// A file operation failed; `path` is then as it was.
pub fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)
        .and_then(|()| std::fs::rename(&tmp, path))
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
}

/// The file whose text tells one state of the grid from the next.
fn generation_path(dir: &Path) -> PathBuf {
    dir.join("generation")
}

/// The grid's generation, or `None` when no grid has been built in `dir`.
pub fn read_generation(dir: &Path) -> Option<String> {
    std::fs::read_to_string(generation_path(dir)).ok()
}

/// Announces that packs have changed: a router that sees a new generation reads every pack again.
///
/// # Errors
///
/// A file operation failed.
pub fn write_generation(dir: &Path, generation: &str) -> io::Result<()> {
    replace(&generation_path(dir), generation.as_bytes())
}

/// An open pack and the places of its tiles.
pub struct Pack {
    file: File,
    entries: HashMap<TileId, (u64, u32)>,
}

impl Pack {
    /// Opens the pack with root `root`; `None` when there is none.
    ///
    /// # Errors
    ///
    /// The file cannot be read or is not a pack.
    pub fn open(dir: &Path, root: TileId) -> io::Result<Option<Pack>> {
        let file = match File::open(pack_path(dir, root)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            file => file?,
        };
        let mut head = [0; 8];
        file.read_exact_at(&mut head, 0)?;
        let count = u32::from_le_bytes(head[4..].try_into().expect("four bytes")) as usize;
        if &head[..4] != MAGIC || count > MAX_TILES {
            return Err(invalid("not a pack"));
        }
        let mut directory = vec![0; count * ENTRY_BYTES];
        file.read_exact_at(&mut directory, 8)?;
        let mut bytes = directory.as_slice();
        let mut entries = HashMap::with_capacity(count);
        for _ in 0..count {
            let [level] = take(&mut bytes)?;
            let x = i32::from_le_bytes(take(&mut bytes)?);
            let y = i32::from_le_bytes(take(&mut bytes)?);
            let offset = u64::from_le_bytes(take(&mut bytes)?);
            let length = u32::from_le_bytes(take(&mut bytes)?);
            entries.insert(TileId::new(level, x, y), (offset, length));
        }
        Ok(Some(Pack { file, entries }))
    }

    /// Whether the pack holds `tile`.
    pub fn contains(&self, tile: TileId) -> bool {
        self.entries.contains_key(&tile)
    }

    /// Reads `tile`; `None` when the pack does not hold it.
    ///
    /// # Errors
    ///
    /// The file cannot be read or is damaged.
    pub fn read(&self, tile: TileId) -> io::Result<Option<Tile>> {
        let Some(&(offset, length)) = self.entries.get(&tile) else {
            return Ok(None);
        };
        // The planes of a tile never deflate to more than about their own size.
        if length as usize > 8 * TILE_AREA {
            return Err(invalid("a tile too large"));
        }
        let mut bytes = vec![0; length as usize];
        self.file.read_exact_at(&mut bytes, offset)?;
        Tile::decode(&bytes).map(Some)
    }
}

/// The root tiles of level `root_level` ([`FINE_ROOT`] or [`COARSE_ROOT`]) whose packs are drawn
/// from what lies in the box `[west, south, east, north]` in degrees, the padding around their
/// tiles counted.
pub fn roots_drawn_from(root_level: u8, bounds: [f64; 4]) -> Vec<TileId> {
    let [west, south, east, north] = bounds;
    let coarsest = root_level.max(MIN_LEVEL);
    let side = f64::from(TILE_CELLS) * f64::from(1u32 << (coarsest - root_level));
    let pad = f64::from(crate::raster::PAD + 2);
    let last = (1 << root_level) - 1;
    let root = |cells: f64| ((cells / side).floor() as i32).clamp(0, last);
    let (x0, y0) = to_cells(coarsest, west, north);
    let (x1, y1) = to_cells(coarsest, east, south);
    let (rows, columns) = (
        root(y0 - pad)..=root(y1 + pad),
        root(x0 - pad)..=root(x1 + pad),
    );
    rows.flat_map(|y| columns.clone().map(move |x| TileId::new(root_level, x, y)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("njord-pack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_pack_gives_back_its_tiles() {
        let dir = temp_dir("round-trip");
        let root = TileId::new(10, 163, 357);
        let mut tile = Tile::uncharted();
        tile.depth = Plane::from_cells((0..TILE_AREA).map(|i| (i % 251) as u8).collect());
        let ids = [root, root.children()[2]];
        let tiles = ids.map(|id| (id, tile.encode()));
        write_pack(&dir, root, &tiles).unwrap();
        let pack = Pack::open(&dir, root).unwrap().unwrap();
        assert_eq!(pack.read(ids[1]).unwrap().unwrap(), tile);
        assert!(pack.read(root.children()[0]).unwrap().is_none());
        assert_eq!(list_packs(&dir).unwrap(), [root]);
        write_pack(&dir, root, &[]).unwrap();
        assert!(Pack::open(&dir, root).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_damaged_pack_is_an_error_and_not_a_panic() {
        let dir = temp_dir("damaged");
        let root = TileId::new(10, 1, 1);
        std::fs::write(pack_path(&dir, root), b"NRG1\xff\xff\xff\xff").unwrap();
        assert!(Pack::open(&dir, root).is_err());
        assert!(Tile::decode(&[1, 9, 0, 0, 0, 1]).is_err());
        assert!(Tile::decode(&[]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
