//! Squarified treemap (Bruls, Huizing, van Wijk).
use super::{Category, Node, ScanTree};
use crate::{EntryKind, RelPath};
use serde::Serialize;
use std::{cmp::Ordering, collections::BinaryHeap};

/// Never more tiles than this in one treemap.
pub const MAX_TILES: usize = 5000;
/// Height of the strip kept for the name at the top of a folder tile.
pub const HEADER_HEIGHT: f64 = 16.0;
const PADDING: f64 = 2.0;
/// Pixels. Smaller items are grouped.
const MIN_AREA: f64 = 12.0;
/// A tile that comes out thinner is left out: its parent shows through.
const MIN_SIDE: f64 = 2.5;
/// Inside of a folder below which its content is not drawn.
const MIN_INSIDE: f64 = 8.0;

/// A rectangle of the treemap. A folder comes before what it contains; the items directly
/// in the requested folder have `depth` 0.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tile {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub depth: u32,
    /// Empty for grouped items.
    pub name: String,
    /// For grouped items, the folder that holds them.
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    /// `Other` for a folder and for grouped items.
    pub category: Category,
    pub grouped: bool,
}

/// Whether a folder tile of this size keeps [`HEADER_HEIGHT`] free for its name.
pub fn has_header(w: f64, h: f64) -> bool {
    w >= 48.0 && h >= 40.0
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// A folder tile whose content is still to lay out.
struct Open {
    area: f64,
    rank: usize,
    dir: u32,
    path: String,
    inside: Rect,
    depth: u32,
}
impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Open {}
impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        self.area.total_cmp(&other.area).then(other.rank.cmp(&self.rank))
    }
}

impl ScanTree {
    /// Nested rectangles for the content of `path`, in a frame of `width` by `height`
    /// pixels. Siblings have areas proportional to their sizes. The same tree content
    /// always gives the same tiles. Empty if `path` is unknown or holds nothing.
    pub fn treemap(&self, path: &RelPath, width: f64, height: f64) -> Vec<Tile> {
        let mut tiles = Vec::new();
        let Some(top) = self.find(path) else { return tiles };
        if !width.is_finite() || !height.is_finite() || width < MIN_SIDE || height < MIN_SIDE {
            return tiles;
        }
        // Biggest folder first: when the tiles run out, only small folders stay closed.
        let mut open = BinaryHeap::from([Open {
            area: width * height,
            rank: 0,
            dir: top,
            path: path.to_string(),
            inside: Rect { x: 0.0, y: 0.0, w: width, h: height },
            depth: 0,
        }]);
        while let Some(o) = open.pop() {
            let room = MAX_TILES - tiles.len();
            if room < 2 {
                break;
            }
            self.lay_out(o, room, &mut tiles, &mut open);
        }
        tiles
    }

    fn lay_out(&self, o: Open, room: usize, tiles: &mut Vec<Tile>, open: &mut BinaryHeap<Open>) {
        let total = self.node(o.dir).bytes;
        if total == 0 {
            return;
        }
        let scale = o.inside.w * o.inside.h / total as f64;
        // `None` is the group of the small ones.
        let mut items: Vec<(u64, Option<u32>)> = Vec::new();
        let mut grouped = 0u64;
        for i in self.child_nodes(o.dir) {
            let bytes = self.node(i).bytes;
            if bytes as f64 * scale >= MIN_AREA {
                items.push((bytes, Some(i)));
            } else {
                grouped = grouped.saturating_add(bytes);
            }
        }
        let name = |i: &Option<u32>| i.map(|i| self.name(self.node(i)));
        let order =
            |a: &(u64, Option<u32>), b: &(u64, Option<u32>)| b.0.cmp(&a.0).then_with(|| name(&a.1).cmp(&name(&b.1)));
        items.sort_unstable_by(order);
        for (bytes, _) in items.drain(items.len().min(room - 1)..) {
            grouped = grouped.saturating_add(bytes);
        }
        if grouped as f64 * scale >= MIN_AREA {
            let item = (grouped, None);
            let at = items.partition_point(|other| order(other, &item) == Ordering::Less);
            items.insert(at, item);
        }

        let areas: Vec<f64> = items.iter().map(|(bytes, _)| *bytes as f64 * scale).collect();
        for ((size, item), r) in items.into_iter().zip(squarify(&areas, o.inside)) {
            if r.w < MIN_SIDE || r.h < MIN_SIDE {
                continue;
            }
            let mut tile = Tile {
                x: r.x,
                y: r.y,
                w: r.w,
                h: r.h,
                depth: o.depth,
                name: String::new(),
                path: o.path.clone(),
                kind: EntryKind::File,
                size,
                category: Category::Other,
                grouped: true,
            };
            if let Some(i) = item {
                let n: &Node = self.node(i);
                tile.name = self.name(n).to_owned();
                if !tile.path.is_empty() {
                    tile.path.push('/');
                }
                tile.path.push_str(&tile.name);
                tile.kind = n.kind;
                tile.category = n.category;
                tile.grouped = false;
                if n.kind == EntryKind::Dir {
                    let head = if has_header(r.w, r.h) { HEADER_HEIGHT } else { PADDING };
                    let inside =
                        Rect { x: r.x + PADDING, y: r.y + head, w: r.w - 2.0 * PADDING, h: r.h - head - PADDING };
                    if inside.w >= MIN_INSIDE && inside.h >= MIN_INSIDE {
                        open.push(Open {
                            area: r.w * r.h,
                            rank: tiles.len() + 1,
                            dir: i,
                            path: tile.path.clone(),
                            inside,
                            depth: o.depth + 1,
                        });
                    }
                }
            }
            tiles.push(tile);
        }
    }
}

/// One rectangle per area, in order. `areas` is sorted, biggest first, and its sum is at
/// most the area of `frame`.
fn squarify(areas: &[f64], frame: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(areas.len());
    let mut free = frame;
    let mut rest = areas;
    while let Some(&biggest) = rest.first() {
        let side = free.w.min(free.h).max(f64::MIN_POSITIVE);
        // Worst aspect ratio of a row, from its sum and its smallest item.
        let worst = |sum: f64, smallest: f64| {
            let s = (sum / side).powi(2);
            (biggest / s).max(s / smallest)
        };
        let mut sum = biggest;
        let mut count = 1;
        while let Some(&next) = rest.get(count) {
            if worst(sum + next, next) > worst(sum, rest[count - 1]) {
                break;
            }
            sum += next;
            count += 1;
        }
        let (row, tail) = rest.split_at(count);
        rest = tail;

        let across = free.w >= free.h;
        let thickness = (sum / side).min(if across { free.w } else { free.h });
        let mut along = 0.0;
        for area in row {
            let length = (area / sum * side).min(side - along).max(0.0);
            out.push(if across {
                Rect { x: free.x, y: free.y + along, w: thickness, h: length }
            } else {
                Rect { x: free.x + along, y: free.y, w: length, h: thickness }
            });
            along += length;
        }
        if across {
            free.x += thickness;
            free.w -= thickness;
        } else {
            free.y += thickness;
            free.h -= thickness;
        }
    }
    out
}
