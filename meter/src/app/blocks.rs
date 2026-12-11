// SPDX-License-Identifier: GPL-2.0-or-later

//! FULL SCALE - the second easter egg game (RUN held two seconds, then picked): a falling-block puzzle on a 10 x 20
//! register. Pieces of four segments fall; shift them (LEFT / RIGHT, or drag on the well), turn them (ROTATE, or tap
//! the well), let them fall faster (DOWN) or drop them (DROP, or swipe down). A full row is a count and goes;
//! four at once read FULL SCALE; an empty register after a clear is an AUTO-ZERO bonus. Every ten counts go a range
//! up (faster). A stack over the top reads OL. The beeper plays its own tunes.
//!
//! Pure logic stepped by time; the screen draws its cells (ui/blocks.slint).

use std::collections::VecDeque;

pub const COLS: usize = 10;
pub const ROWS: usize = 20;
/// The well on the screen: a cell's size and the well's top-left corner (window pixels).
pub const CELL: f32 = 26.0;
pub const WELL_X: f32 = (1024.0 - COLS as f32 * CELL) / 2.0;
pub const WELL_Y: f32 = 72.0;
/// Rows per range.
const PER_LEVEL: u32 = 10;
/// How long full rows glow before they go.
const CLEAR_SECS: f64 = 0.32;
/// How long a landed piece may still slide.
const LOCK_SECS: f64 = 0.5;
const MAX_SLIDES: u32 = 15;

// the notes of the tunes, in Hz
const D5: u32 = 587;
const E5: u32 = 659;
const G5: u32 = 784;
const A5: u32 = 880;
const B5: u32 = 988;
const C6: u32 = 1047;
const D6: u32 = 1175;
const E6: u32 = 1319;
const G6: u32 = 1568;
const A6: u32 = 1760;
const C7: u32 = 2093;
const D7: u32 = 2349;
const E7: u32 = 2637;
const G7: u32 = 3136;

/// The pieces: their cells in a box of `n` x `n`, as they spawn.
const SHAPES: [(&[(i32, i32); 4], i32); 7] = [
    (&[(0, 1), (1, 1), (2, 1), (3, 1)], 4),
    (&[(0, 0), (1, 0), (0, 1), (1, 1)], 2),
    (&[(1, 0), (0, 1), (1, 1), (2, 1)], 3),
    (&[(1, 0), (2, 0), (0, 1), (1, 1)], 3),
    (&[(0, 0), (1, 0), (1, 1), (2, 1)], 3),
    (&[(0, 0), (0, 1), (1, 1), (2, 1)], 3),
    (&[(2, 0), (0, 1), (1, 1), (2, 1)], 3),
];

/// A piece's colour (the meter's function colours), 0xRRGGBB.
pub fn color(kind: u8) -> u32 {
    const C: [u32; 7] = [0x35d6ff, 0xf2f020, 0xe068ff, 0x45e57a, 0xff4d5e, 0x4d7dff, 0xff9a2e];
    C[kind as usize % 7]
}

/// A piece's cells at its rotation, relative to its box.
pub fn cells(kind: u8, rot: u8) -> [(i32, i32); 4] {
    let (shape, n) = SHAPES[kind as usize % 7];
    let mut c = *shape;
    for _ in 0..rot % 4 {
        for p in &mut c {
            *p = (n - 1 - p.1, p.0);
        }
    }
    c
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub kind: u8,
    pub rot: u8,
    pub x: i32,
    pub y: i32,
}

impl Piece {
    pub fn cells(self) -> impl Iterator<Item = (i32, i32)> {
        cells(self.kind, self.rot).into_iter().map(move |(cx, cy)| (self.x + cx, self.y + cy))
    }
}

/// A spark of a clear, in window pixels.
#[derive(Clone, Debug)]
pub struct Spark {
    pub x: f32,
    pub y: f32,
    vx: f32,
    vy: f32,
    pub life: f32,
    pub color: u32,
}

pub struct Blocks {
    rng: u64,
    /// Seconds since the start.
    pub t: f64,
    /// The register: 0 empty, else the piece's kind + 1.
    pub grid: [[u8; COLS]; ROWS],
    pub piece: Piece,
    pub next: u8,
    bag: Vec<u8>,
    pub score: u32,
    pub best: u32,
    /// Full rows so far.
    pub rows: u32,
    pub level: u32,
    fall_in: f64,
    landed_at: Option<f64>,
    slides: u32,
    /// Full rows glowing before they go, until `clear_until`.
    pub clearing: Vec<usize>,
    clear_until: f64,
    pub sparks: Vec<Spark>,
    pub msg: Option<super::game::Msg>,
    pub flash_until: f64,
    pub over: bool,
    pub sound: bool,
    beeps: VecDeque<(f64, Option<u32>)>,
}

impl Blocks {
    pub fn new(seed: u64, best: u32, sound: bool) -> Self {
        let mut b = Self {
            rng: seed | 1,
            t: 0.0,
            grid: [[0; COLS]; ROWS],
            piece: Piece { kind: 0, rot: 0, x: 0, y: 0 },
            next: 0,
            bag: Vec::new(),
            score: 0,
            best,
            rows: 0,
            level: 0,
            fall_in: 0.0,
            landed_at: None,
            slides: 0,
            clearing: Vec::new(),
            clear_until: 0.0,
            sparks: Vec::new(),
            msg: None,
            flash_until: 0.0,
            over: false,
            sound,
            beeps: VecDeque::new(),
        };
        b.next = b.draw();
        b.spawn();
        b.say("FILL THE REGISTER", 0xffffff, 2.0);
        b.tune(&[(G5, 80, 30), (D6, 80, 30), (G6, 80, 30), (D7, 90, 20), (G6, 220, 0)]);
        b
    }

    fn rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 32) as u32
    }

    /// The next kind: all seven shuffled in a bag, the bag refilled when empty.
    fn draw(&mut self) -> u8 {
        if self.bag.is_empty() {
            self.bag = (0..7).collect();
            for i in (1..self.bag.len()).rev() {
                let j = self.rand() as usize % (i + 1);
                self.bag.swap(i, j);
            }
        }
        self.bag.pop().unwrap_or(0)
    }

    fn say(&mut self, text: &str, color: u32, secs: f64) {
        self.msg = Some(super::game::Msg { text: text.to_string(), color, until: self.t + secs });
    }

    /// A tune on the beeper: (pitch Hz, on ms, off ms); a new one cuts what is still queued.
    fn tune(&mut self, notes: &[(u32, u32, u32)]) {
        self.beeps.clear();
        let mut at = self.t;
        for &(hz, on, off) in notes {
            self.beeps.push_back((at, Some(hz)));
            at += on as f64 / 1000.0;
            self.beeps.push_back((at, None));
            at += off as f64 / 1000.0;
        }
    }

    /// A short blip - only if no tune is playing.
    fn blip(&mut self, hz: u32, ms: u32) {
        if self.beeps.is_empty() {
            self.tune(&[(hz, ms, 0)]);
        }
    }

    /// The beeper's state now, when it changes: `Some(Some(hz))` a note, `Some(None)` quiet.
    pub fn beeper(&mut self) -> Option<Option<u32>> {
        let mut last = None;
        while self.beeps.front().is_some_and(|&(at, _)| at <= self.t) {
            last = self.beeps.pop_front().map(|(_, note)| note);
        }
        if self.sound { last } else { last.map(|_| None) }
    }

    /// The range the level stands for.
    pub fn range_name(&self) -> String {
        const R: [&str; 5] = ["100 mV", "1 V", "10 V", "100 V", "1000 V"];
        match R.get(self.level as usize) {
            Some(r) => (*r).to_string(),
            None => format!("OVER RANGE x{}", self.level as usize - R.len() + 1),
        }
    }

    /// How far along the current range (0..1).
    pub fn range_progress(&self) -> f32 {
        (self.rows % PER_LEVEL) as f32 / PER_LEVEL as f32
    }

    /// Seconds per row of fall.
    fn fall_secs(&self) -> f64 {
        (0.8 * 0.8f64.powi(self.level as i32)).max(0.05)
    }

    fn fits(&self, p: Piece) -> bool {
        p.cells().all(|(x, y)| {
            (0..COLS as i32).contains(&x) && y < ROWS as i32 && (y < 0 || self.grid[y as usize][x as usize] == 0)
        })
    }

    fn spawn(&mut self) {
        let kind = self.next;
        self.next = self.draw();
        let n = SHAPES[kind as usize].1;
        self.piece = Piece { kind, rot: 0, x: (COLS as i32 - n) / 2, y: if n == 4 { -1 } else { 0 } };
        self.fall_in = self.fall_secs();
        self.landed_at = None;
        self.slides = 0;
        if !self.fits(self.piece) {
            self.game_over();
        }
    }

    fn game_over(&mut self) {
        self.over = true;
        self.best = self.best.max(self.score);
        self.msg = None;
        self.flash_until = self.t + 0.4;
        self.tune(&[(E6, 180, 40), (B5, 180, 40), (G5, 180, 40), (E5, 180, 40), (D5, 600, 0)]);
    }

    /// Whether the piece is busy - a clear glowing, or the game over.
    fn idle(&self) -> bool {
        self.over || !self.clearing.is_empty()
    }

    /// A move or a turn of a landed piece: it may slide a little longer.
    fn slid(&mut self) {
        if self.landed_at.is_some() && self.slides < MAX_SLIDES {
            self.slides += 1;
            self.landed_at = Some(self.t);
        }
    }

    /// A shift by `dx` columns.
    pub fn shift(&mut self, dx: i32) -> bool {
        if self.idle() {
            return false;
        }
        let p = Piece { x: self.piece.x + dx, ..self.piece };
        if self.fits(p) {
            self.piece = p;
            self.slid();
            self.blip(C7, 12);
            true
        } else {
            false
        }
    }

    /// A quarter turn clockwise, nudged off a wall or the stack if it must be.
    pub fn rotate(&mut self) -> bool {
        if self.idle() {
            return false;
        }
        let r = Piece { rot: (self.piece.rot + 1) % 4, ..self.piece };
        for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (-2, 0), (2, 0), (0, -1)] {
            let p = Piece { x: r.x + dx, y: r.y + dy, ..r };
            if self.fits(p) {
                self.piece = p;
                self.slid();
                self.blip(E7, 18);
                return true;
            }
        }
        false
    }

    /// One row down, a point for it; landed, it locks.
    pub fn soft(&mut self) {
        if self.idle() {
            return;
        }
        let p = Piece { y: self.piece.y + 1, ..self.piece };
        if self.fits(p) {
            self.piece = p;
            self.score += 1;
            self.fall_in = self.fall_secs();
        } else {
            self.lock();
        }
    }

    /// Down to where it lands at once, two points a row.
    pub fn drop(&mut self) {
        if self.idle() {
            return;
        }
        let g = self.ghost();
        self.score += 2 * (g.y - self.piece.y).max(0) as u32;
        self.piece = g;
        self.lock();
    }

    /// Where the piece would land.
    pub fn ghost(&self) -> Piece {
        let mut g = self.piece;
        while self.fits(Piece { y: g.y + 1, ..g }) {
            g.y += 1;
        }
        g
    }

    fn lock(&mut self) {
        let p = self.piece;
        let mut above = false;
        for (x, y) in p.cells() {
            if y < 0 {
                above = true;
            } else {
                self.grid[y as usize][x as usize] = p.kind + 1;
            }
        }
        if above {
            self.game_over();
            return;
        }
        self.clearing = (0..ROWS).filter(|&r| self.grid[r].iter().all(|&c| c != 0)).collect();
        if self.clearing.is_empty() {
            self.blip(G5, 30);
            self.spawn();
            return;
        }
        let n = self.clearing.len();
        self.clear_until = self.t + CLEAR_SECS;
        const POINTS: [u32; 5] = [0, 100, 250, 500, 1000];
        self.score += POINTS[n] * (self.level + 1);
        for r in self.clearing.clone() {
            let y = WELL_Y + (r as f32 + 0.5) * CELL;
            for c in 0..COLS {
                let x = WELL_X + (c as f32 + 0.5) * CELL;
                let col = color(self.grid[r][c].saturating_sub(1));
                for _ in 0..2 {
                    let a = (self.rand() % 6283) as f32 / 1000.0;
                    let v = 80.0 + (self.rand() % 240) as f32;
                    let life = 0.45 + (self.rand() % 300) as f32 / 1000.0;
                    self.sparks.push(Spark { x, y, vx: a.cos() * v, vy: a.sin() * v - 100.0, life, color: col });
                }
            }
        }
        if n == 4 {
            self.say("FULL SCALE!", 0xf2f020, 1.6);
            self.flash_until = self.t + 0.25;
            self.tune(&[(C6, 70, 10), (E6, 70, 10), (G6, 70, 10), (C7, 70, 10), (E7, 70, 10), (G7, 260, 0)]);
        } else {
            self.say(&format!("+{n} COUNT{}", if n > 1 { "S" } else { "" }), 0x45e57a, 1.0);
            let notes = [(A5, 60, 10), (D6, 60, 10), (A6, 60, 10)];
            let mut t: Vec<_> = notes[..n].to_vec();
            if let Some(l) = t.last_mut() {
                l.1 = 140;
            }
            self.tune(&t);
        }
    }

    /// The glowing rows go, the rows above come down; a range up every ten rows.
    fn finish_clear(&mut self) {
        let gone = std::mem::take(&mut self.clearing);
        let mut kept: Vec<[u8; COLS]> = (0..ROWS).filter(|r| !gone.contains(r)).map(|r| self.grid[r]).collect();
        while kept.len() < ROWS {
            kept.insert(0, [0; COLS]);
        }
        self.grid.copy_from_slice(&kept);
        let before = self.rows / PER_LEVEL;
        self.rows += gone.len() as u32;
        if self.grid.iter().all(|r| r.iter().all(|&c| c == 0)) {
            self.score += 2000 * (self.level + 1);
            self.say("AUTO-ZERO!  +BONUS", 0x35d6ff, 1.8);
            self.tune(&[(G6, 60, 20), (C7, 60, 20), (G6, 60, 20), (C7, 60, 20), (G7, 300, 0)]);
        }
        if self.rows / PER_LEVEL > before {
            self.level = self.rows / PER_LEVEL;
            self.say(&format!("RANGE UP  {}", self.range_name()), 0x45e57a, 1.8);
            self.tune(&[(G6, 70, 15), (C7, 70, 15), (E7, 70, 15), (G7, 240, 0)]);
        }
        self.spawn();
    }

    /// Time passes: `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        self.t += dt as f64;
        for s in &mut self.sparks {
            s.x += s.vx * dt;
            s.y += s.vy * dt;
            s.vy += 500.0 * dt;
            s.life -= dt;
        }
        self.sparks.retain(|s| s.life > 0.0);
        if self.msg.as_ref().is_some_and(|m| self.t > m.until) {
            self.msg = None;
        }
        if self.over {
            return;
        }
        if !self.clearing.is_empty() {
            if self.t >= self.clear_until {
                self.finish_clear();
            }
            return;
        }
        let down = Piece { y: self.piece.y + 1, ..self.piece };
        if self.fits(down) {
            self.landed_at = None;
            self.fall_in -= dt as f64;
            if self.fall_in <= 0.0 {
                self.piece = down;
                self.fall_in += self.fall_secs();
            }
        } else {
            let at = *self.landed_at.get_or_insert(self.t);
            if self.t - at >= LOCK_SECS {
                self.lock();
            }
        }
    }

    /// The stack over the top at once (the scripts' look at the OL screen).
    pub fn overflow(&mut self) {
        self.game_over();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(b: &mut Blocks, secs: f32) {
        for _ in 0..(secs / 0.02) as usize {
            b.step(0.02);
        }
    }

    #[test]
    fn rotations_keep_four_cells_and_come_round() {
        for k in 0..7 {
            assert_eq!(cells(k, 4), cells(k, 0));
            let mut c = cells(k, 1).to_vec();
            c.sort();
            c.dedup();
            assert_eq!(c.len(), 4);
        }
    }

    #[test]
    fn a_full_row_glows_goes_and_counts() {
        let mut b = Blocks::new(3, 0, true);
        // the bottom row full but for the two right columns; an O piece fills them
        for c in 0..COLS - 2 {
            b.grid[ROWS - 1][c] = 1;
            b.grid[ROWS - 2][c] = 1;
        }
        b.piece = Piece { kind: 1, rot: 0, x: COLS as i32 - 2, y: 0 };
        b.drop();
        assert_eq!(b.clearing, vec![ROWS - 2, ROWS - 1]);
        run(&mut b, 0.5);
        assert!(b.clearing.is_empty());
        assert_eq!(b.rows, 2);
        assert!(b.grid.iter().all(|r| r.iter().all(|&c| c == 0)), "all gone: an AUTO-ZERO");
        assert!(b.score >= 250 + 2000);
    }

    #[test]
    fn pieces_fall_land_and_a_full_stack_reads_ol() {
        let mut b = Blocks::new(9, 0, false);
        let y0 = b.piece.y;
        run(&mut b, 1.0);
        assert!(b.piece.y > y0, "it falls");
        // walls hold it
        for _ in 0..12 {
            b.shift(-1);
        }
        assert!(b.piece.cells().all(|(x, _)| x >= 0));
        let mut drops = 0;
        while !b.over && drops < 200 {
            b.drop();
            run(&mut b, 0.4);
            drops += 1;
        }
        assert!(b.over, "the stack reached the top");
        assert_eq!(b.beeper(), Some(None), "muted");
    }

    #[test]
    fn a_landed_piece_locks_after_a_moment() {
        let mut b = Blocks::new(5, 0, true);
        b.piece = b.ghost();
        let p = b.piece;
        run(&mut b, 0.3);
        assert_eq!(b.piece, p, "still sliding");
        run(&mut b, 0.4);
        assert_ne!(b.piece, p, "locked, the next one is in");
        assert!(b.grid.iter().any(|r| r.iter().any(|&c| c != 0)));
    }
}
