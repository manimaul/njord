//! The cheapest path over the cells of one level (A*).
//!
//! A step goes to one of eight neighbors and costs its length times the mean cost of the two cells.
//! A diagonal step needs both cells it passes between to be open, so a path never squeezes through
//! the corner of an obstacle.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::cost::{BLOCKED, Budget, LEAST, OPEN, Stop};

/// The eight neighbors: east, west, south, north, then the diagonals.
pub const STEPS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// Cells along one side of a page of bookkeeping.
const PAGE: i32 = 64;
const PAGE_AREA: usize = (PAGE * PAGE) as usize;
const CLOSED: u8 = 0x80;
const NO_STEP: u8 = 0x0f;

/// How a search ended that was not stopped.
pub enum Outcome {
    /// The cheapest path, from start to goal, and its cost in cells of open water.
    Found { path: Vec<(i32, i32)>, cost: f32 },
    /// The goal cannot be reached. Every cell that can be is given.
    Closed { reached: Reached },
}

struct Page {
    /// The cost of the best way found to each cell.
    cost: [f32; PAGE_AREA],
    /// The step each cell was reached by, and whether its cost is final.
    step: [u8; PAGE_AREA],
}

/// The bookkeeping of a search, allocated where it goes.
struct Pages<'b> {
    index: HashMap<(i32, i32), usize>,
    pages: Vec<Box<Page>>,
    last: ((i32, i32), usize),
    budget: &'b Budget,
}

impl Pages<'_> {
    #[inline]
    fn place(&mut self, x: i32, y: i32) -> (usize, usize) {
        let key = (x.div_euclid(PAGE), y.div_euclid(PAGE));
        let cell = (y.rem_euclid(PAGE) * PAGE + x.rem_euclid(PAGE)) as usize;
        if self.last.0 == key && !self.pages.is_empty() {
            return (self.last.1, cell);
        }
        let page = *self.index.entry(key).or_insert_with(|| {
            self.budget.take(size_of::<Page>());
            self.pages.push(Box::new(Page {
                cost: [f32::INFINITY; PAGE_AREA],
                step: [NO_STEP; PAGE_AREA],
            }));
            self.pages.len() - 1
        });
        self.last = (key, page);
        (page, cell)
    }
}

impl Drop for Pages<'_> {
    fn drop(&mut self) {
        self.budget.give_back(self.pages.len() * size_of::<Page>());
    }
}

/// The cells a search reached before it ran out of them.
pub struct Reached(Vec<(i32, i32)>);

impl Reached {
    pub fn cells(&self) -> &[(i32, i32)] {
        &self.0
    }
}

struct Entry {
    estimate: f32,
    x: i32,
    y: i32,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Entry {
    /// The least estimate is the greatest entry, as [`BinaryHeap`] gives the greatest first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.estimate.total_cmp(&self.estimate)
    }
}

/// Finds the cheapest path from `start` to `goal`.
///
/// `cost` is a cell's cost ([`BLOCKED`] for none) and must bound the search itself. `open` tells
/// whether a step, given by its cell and its index in [`STEPS`], may be taken. `weight` is 1 for the
/// cheapest path; more looks less far around and may cost up to that factor more.
///
/// # Errors
///
/// The [`Stop`] of `budget` that ended the search.
pub fn find(
    start: (i32, i32),
    goal: (i32, i32),
    cost: &impl Fn(i32, i32) -> u8,
    open: &impl Fn(i32, i32, usize) -> bool,
    weight: f32,
    budget: &Budget,
) -> Result<Outcome, Stop> {
    let scale = weight * f32::from(LEAST) / f32::from(OPEN);
    let ahead = |x: i32, y: i32| {
        let (dx, dy) = ((goal.0 - x).abs() as f32, (goal.1 - y).abs() as f32);
        scale * (dx.max(dy) + (std::f32::consts::SQRT_2 - 1.0) * dx.min(dy))
    };
    let mut pages = Pages {
        index: HashMap::new(),
        pages: Vec::new(),
        last: ((0, 0), 0),
        budget,
    };
    let mut heap = BinaryHeap::new();
    let (page, cell) = pages.place(start.0, start.1);
    pages.pages[page].cost[cell] = 0.0;
    heap.push(Entry {
        estimate: ahead(start.0, start.1),
        x: start.0,
        y: start.1,
    });
    let mut count = 0u32;
    while let Some(Entry { x, y, .. }) = heap.pop() {
        let (page, cell) = pages.place(x, y);
        let here = &mut pages.pages[page];
        if here.step[cell] & CLOSED != 0 {
            continue;
        }
        here.step[cell] |= CLOSED;
        let so_far = here.cost[cell];
        if (x, y) == goal {
            return Ok(Outcome::Found {
                path: path_to(&mut pages, goal),
                cost: so_far,
            });
        }
        count += 1;
        if count.is_multiple_of(4096) {
            budget.check()?;
        }
        let own = f32::from(cost(x, y));
        let mut costs = [BLOCKED; 8];
        for (i, (dx, dy)) in STEPS.iter().enumerate() {
            // The four sides come first, and decide the diagonals between them.
            if i >= 4 {
                let side_x = if *dx > 0 { costs[0] } else { costs[1] };
                let side_y = if *dy > 0 { costs[2] } else { costs[3] };
                if side_x == BLOCKED || side_y == BLOCKED {
                    continue;
                }
            }
            let (nx, ny) = (x + dx, y + dy);
            costs[i] = cost(nx, ny);
            if costs[i] == BLOCKED || !open(x, y, i) {
                continue;
            }
            let length = if i < 4 { 1.0 } else { std::f32::consts::SQRT_2 };
            let total = so_far + length * (own + f32::from(costs[i])) / (2.0 * f32::from(OPEN));
            let (page, cell) = pages.place(nx, ny);
            let there = &mut pages.pages[page];
            if there.step[cell] & CLOSED == 0 && total < there.cost[cell] {
                there.cost[cell] = total;
                there.step[cell] = i as u8;
                heap.push(Entry {
                    estimate: total + ahead(nx, ny),
                    x: nx,
                    y: ny,
                });
            }
        }
    }
    budget.check()?;
    let mut reached = Vec::new();
    for (&(px, py), &page) in &pages.index {
        for (cell, step) in pages.pages[page].step.iter().enumerate() {
            if step & CLOSED != 0 {
                let cell = cell as i32;
                reached.push((px * PAGE + cell % PAGE, py * PAGE + cell / PAGE));
            }
        }
    }
    Ok(Outcome::Closed {
        reached: Reached(reached),
    })
}

fn path_to(pages: &mut Pages, goal: (i32, i32)) -> Vec<(i32, i32)> {
    let mut path = vec![goal];
    let (mut x, mut y) = goal;
    loop {
        let (page, cell) = pages.place(x, y);
        let step = pages.pages[page].step[cell] & !CLOSED;
        if step == NO_STEP {
            break;
        }
        let (dx, dy) = STEPS[usize::from(step)];
        (x, y) = (x - dx, y - dy);
        path.push((x, y));
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    fn budget(memory: usize) -> Budget {
        Budget::new(
            Instant::now() + Duration::from_secs(20),
            memory,
            Arc::new(AtomicBool::new(false)),
        )
    }

    /// A map where `#` is blocked, `3` costs three times open water, and anything else is open.
    fn search(map: &[&str], start: (i32, i32), goal: (i32, i32)) -> Outcome {
        let cost = |x: i32, y: i32| match usize::try_from(y)
            .ok()
            .and_then(|y| map.get(y))
            .and_then(|row| row.as_bytes().get(usize::try_from(x).ok()?))
        {
            None | Some(b'#') => BLOCKED,
            Some(b'3') => 3 * OPEN,
            Some(_) => OPEN,
        };
        find(start, goal, &cost, &|_, _, _| true, 1.0, &budget(1 << 24)).unwrap()
    }

    #[test]
    fn goes_around_a_wall() {
        let Outcome::Found { path, cost } = search(&[".....", ".###.", "....."], (0, 1), (4, 1))
        else {
            panic!("no path");
        };
        assert_eq!((path[0], *path.last().unwrap()), ((0, 1), (4, 1)));
        // Up, along and down: the corners of the wall are not cut.
        assert_eq!(cost, 6.0);
    }

    #[test]
    fn does_not_squeeze_between_two_corners() {
        let Outcome::Closed { reached } = search(&[".#", "#."], (0, 0), (1, 1)) else {
            panic!("a path through the corner");
        };
        assert_eq!(reached.cells(), [(0, 0)]);
    }

    #[test]
    fn crosses_costly_water_the_short_way() {
        let Outcome::Found { path, .. } = search(
            &[
                "..........",
                "..........",
                "3333333333",
                "3333333333",
                "..........",
            ],
            (0, 0),
            (9, 4),
        ) else {
            panic!("no path");
        };
        assert_eq!(path.iter().filter(|(_, y)| (2..4).contains(y)).count(), 2);
    }

    #[test]
    fn stops_at_its_memory() {
        let result = find(
            (0, 0),
            (1_000_000, 0),
            &|_, _| OPEN,
            &|_, _, _| true,
            0.0,
            &budget(1 << 20),
        );
        assert!(matches!(result, Err(Stop::Memory)));
    }
}
