//! Per-frame measurements shared by the tracker overlay and the effect renderer.
pub const DISPLAY_POINTS: u32 = 9001;

/// AE 26 gives each track point one of these colors.
const COLORS: [[u8; 3]; 12] = [
    [0xff, 0x33, 0x33],
    [0xff, 0x62, 0x33],
    [0x91, 0xff, 0x33],
    [0x33, 0xff, 0x43],
    [0x33, 0xff, 0x81],
    [0x33, 0xff, 0xef],
    [0x33, 0xa1, 0xff],
    [0x33, 0x62, 0xff],
    [0x72, 0x33, 0xff],
    [0xe0, 0x33, 0xff],
    [0xff, 0x33, 0xe0],
    [0xff, 0x33, 0x72],
];

/// A point's mark at size 1, measured in AE 26.2 (pixels): four bars along the
/// diagonals, each `[from, to, half width]` from the point, the colored bar on
/// a darker one.
pub const BAR: [f32; 3] = [6.4, 12.2, 2.0];
pub const EDGE: [f32; 3] = [4.2, 14.5, 4.2];
/// The darker bar's share of the color, and its opacity.
pub const EDGE_SHADE: f32 = 0.66;
pub const EDGE_OPACITY: f32 = 0.75;

/// What the points of a frame share; the frame's first row.
#[derive(Clone, Copy)]
pub struct Shot {
    /// The camera's zoom in pixels, 0 in a recording without one.
    pub zoom: f32,
    /// Points up to this depth show at full size.
    pub near: f32,
}
#[derive(Clone, Copy)]
pub struct TrackPoint {
    pub id: u32,
    pub source: [f32; 2],
    pub projected: [f32; 2],
    /// How far in front of the camera the point is, in composition pixels.
    /// Negative for a 2D measurement without a solved landmark.
    pub depth: f32,
}
const BYTES: usize = 24;
const SHOT: u32 = u32::MAX;
fn row(id: u32, values: [f32; 5], buffer: &mut Vec<u8>) {
    buffer.extend(id.to_le_bytes());
    buffer.extend(values.into_iter().flat_map(f32::to_le_bytes));
}
/// Room for a frame of `points`.
pub const fn bytes(points: usize) -> usize {
    (points + 1) * BYTES
}
impl Shot {
    pub fn append(self, buffer: &mut Vec<u8>) {
        row(SHOT, [self.zoom, self.near, 0., 0., 0.], buffer);
    }
}
impl TrackPoint {
    pub fn append(self, buffer: &mut Vec<u8>) {
        let ([a, b], [c, d]) = (self.source, self.projected);
        row(self.id, [a, b, c, d, self.depth], buffer);
    }
    pub fn read(buffer: &[u8]) -> (Shot, impl Iterator<Item = Self> + '_) {
        let mut rows = buffer.as_chunks::<BYTES>().0.iter().map(|row| {
            let words = row.as_chunks::<4>().0;
            let f = |i: usize| f32::from_le_bytes(words[i]);
            Self {
                id: u32::from_le_bytes(words[0]),
                source: [f(1), f(2)],
                projected: [f(3), f(4)],
                depth: f(5),
            }
        });
        let first = rows.next();
        let shot = first.filter(|r| r.id == SHOT);
        let points = first.filter(|r| r.id != SHOT).into_iter().chain(rows);
        let [zoom, near] = shot.map_or([0., f32::INFINITY], |r| r.source);
        (Shot { zoom, near }, points)
    }
    pub fn position(self, source: bool) -> Option<[f32; 2]> {
        if source {
            Some(self.source)
        } else {
            (self.depth >= 0.).then_some(self.projected)
        }
    }
    /// The size the point's mark shows at: smaller the farther it is.
    pub fn size(self, shot: Shot) -> f32 {
        if self.depth < 0. {
            0.5
        } else {
            (shot.near / self.depth).min(1.)
        }
    }
}
/// The color AE's look gives a point's mark, solid and null.
pub fn color(id: u32) -> [u8; 3] {
    // Neighbours are measured one after another: scatter them.
    COLORS[(id.wrapping_mul(0x9e37_79b1) >> 16) as usize % COLORS.len()]
}
