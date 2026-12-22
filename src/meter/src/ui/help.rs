// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Help's page on current or power as the screen sets it (app/help.rs has its words; design/demo/demo.css `.hpair`,
//! `.hcap`, `.hidea`, `.hsteps`, `.hprose`, `.snote.tall` its measures): the drawings with their captions and the
//! idea under them, the warning, the numbered steps, a paragraph. Every line is wrapped here by the face's own
//! advances (glyphs.rs) and placed from the pane's content top, for ui/settings.slint to draw at the page's level
//! (`Meter.help-lines`); the rows hold only their room. The words are in Roboto Medium, as all of the screen's are.

use super::circuit::{self, role};
use super::glyphs::text_width;
use super::layout::{INSET, PANE};
use crate::app::help::Figures;
use crate::app::settings::Kind;

/// The rows' text, across: from the card's padding to the controls' right end.
const LEFT: i32 = INSET;
const RIGHT: i32 = PANE.w - INSET;
/// The drawings' row: its padding (in the card's, so 16 px from the card's edge as the demo's), the gap between the
/// pair and the one drawing's to its caption, the drawing to its caption under it, the widest a caption beside one
/// is, the pair to the idea.
const FIG_PAD: i32 = 8;
const PAIR_GAP: i32 = 24;
const ONE_GAP: i32 = 28;
const CAP_GAP: i32 = 8;
const CAP_MAX: i32 = 360;
const IDEA_GAP: i32 = 16;
/// A warning's text: in from the card's padding past its icon and the gap.
const WARN_X: i32 = INSET + 16 + 10;

/// A line of text, placed: its box from the pane's content top, its words, its size and its colour (by
/// [`circuit::role`]). Its words sit centred in the box's height, as a line of CSS's line height does.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub text: String,
    pub size: f32,
    pub role: i32,
}

/// A Help row set: its lines, where its drawings go, and its height.
#[derive(Debug, Default)]
pub struct Set {
    pub lines: Vec<Line>,
    pub figures: Vec<(i32, i32)>,
    pub h: i32,
}

/// `text` in lines no wider than `room` at `size` px, broken between words (a word wider than the room on its own).
pub fn wrap(text: &str, room: i32, size: f32) -> Vec<String> {
    let space = text_width(" ", size, true);
    let mut lines: Vec<(String, f32)> = Vec::new();
    for word in text.split_whitespace() {
        let w = text_width(word, size, true);
        match lines.last_mut() {
            Some((line, at)) if *at + space + w <= room as f32 => {
                line.push(' ');
                line.push_str(word);
                *at += space + w;
            }
            _ => lines.push((word.to_string(), w)),
        }
    }
    lines.into_iter().map(|(l, _)| l).collect()
}

/// Puts `text` wrapped to `w` at (`x`, `y`), a line every `line` px; returns the height it takes.
#[allow(clippy::too_many_arguments)]
fn put(out: &mut Vec<Line>, text: &str, x: i32, y: i32, w: i32, size: f32, line: i32, role: i32) -> i32 {
    let lines = wrap(text, w, size);
    let n = lines.len() as i32;
    for (i, text) in lines.into_iter().enumerate() {
        out.push(Line { x, y: y + i as i32 * line, w, h: line, text, size, role });
    }
    n * line
}

/// A caption's height at width `w`: its title over its note.
fn caption_h(cap: &(String, String), w: i32) -> i32 {
    wrap(&cap.0, w, 16.0).len() as i32 * 22 + 2 + wrap(&cap.1, w, 14.0).len() as i32 * 20
}

fn caption(out: &mut Vec<Line>, cap: &(String, String), x: i32, y: i32, w: i32) {
    let title = put(out, &cap.0, x, y, w, 16.0, 22, role::TEXT);
    put(out, &cap.1, x, y + title + 2, w, 14.0, 20, role::LABEL);
}

/// The drawings over their captions - two side by side, or one with its caption beside it, centred on it - and the
/// idea under them.
fn figures(f: &Figures, top: i32) -> Set {
    let sizes = circuit::sizes(f.topic, &f.load);
    let mut s = Set::default();
    let y = top + FIG_PAD;
    let pair_h = if sizes.len() == 1 {
        let (w, h) = sizes[0];
        let cx = LEFT + w + ONE_GAP;
        let cw = CAP_MAX.min(RIGHT - cx);
        let ch = f.caps.first().map_or(0, |c| caption_h(c, cw));
        let block = h.max(ch);
        s.figures.push((LEFT, y + (block - h) / 2));
        if let Some(c) = f.caps.first() {
            caption(&mut s.lines, c, cx, y + (block - ch) / 2, cw);
        }
        block
    } else {
        let cw = (RIGHT - LEFT - PAIR_GAP) / 2;
        let fig_h = sizes.iter().map(|&(_, h)| h).max().unwrap_or(0);
        let mut caps_h = 0;
        for (i, _) in sizes.iter().enumerate() {
            let x = LEFT + i as i32 * (cw + PAIR_GAP);
            s.figures.push((x, y));
            if let Some(c) = f.caps.get(i) {
                caption(&mut s.lines, c, x, y + fig_h + CAP_GAP, cw);
                caps_h = caps_h.max(caption_h(c, cw));
            }
        }
        fig_h + CAP_GAP + caps_h
    };
    let idea = put(&mut s.lines, &f.idea, LEFT, y + pair_h + IDEA_GAP, RIGHT - LEFT, 16.0, 24, role::TEXT);
    s.h = FIG_PAD + pair_h + IDEA_GAP + idea + FIG_PAD;
    s
}

/// Numbered steps: the number dim at the left, the step's lines beside it.
fn steps(items: &[String], top: i32) -> Set {
    let mut s = Set::default();
    let mut y = top + 4;
    for (i, step) in items.iter().enumerate() {
        y += 8;
        let n = (i + 1).to_string();
        s.lines.push(Line { x: LEFT, y, w: 12, h: 24, text: n, size: 16.0, role: role::DIM });
        y += put(&mut s.lines, step, LEFT + 24, y, RIGHT - LEFT - 24, 16.0, 24, role::TEXT) + 8;
    }
    s.h = y + 4 - top;
    s
}

/// The lines and the room of a Help row (its top `top` from the pane's content top); `None` for any other row.
pub fn set(kind: &Kind, top: i32) -> Option<Set> {
    match kind {
        Kind::Figures(f) => Some(figures(f, top)),
        Kind::Steps(items) => Some(steps(items, top)),
        Kind::Prose(text) => {
            let mut s = Set::default();
            s.h = 12 + put(&mut s.lines, text, LEFT, top + 12, RIGHT - LEFT, 16.0, 24, role::LABEL) + 8;
            Some(s)
        }
        // (the icon is the row's own, ui/settings.slint)
        Kind::Warn(text) => {
            let mut s = Set::default();
            s.h = 6 + put(&mut s.lines, text, WARN_X, top + 6, RIGHT - WARN_X, 16.0, 22, role::TEXT) + 6;
            Some(s)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::wiring::Topic;

    /// Every line fits its room, and the lines come in order down the row, inside it.
    #[test]
    fn lines_fit_their_room_and_their_row() {
        for topic in [Topic::Dci, Topic::Aci, Topic::DcPower, Topic::DcPowerSense, Topic::AcPower] {
            let help = crate::app::help::of(topic).expect("a page of its own");
            let kinds = [
                Kind::Figures(help.figures.clone()),
                Kind::Warn(help.warn.clone()),
                Kind::Steps(help.steps.clone()),
                Kind::Prose(help.drop.clone()),
            ];
            for kind in kinds {
                let s = set(&kind, 100).expect("a Help row");
                assert!(!s.lines.is_empty());
                for l in &s.lines {
                    let w = text_width(&l.text, l.size, true);
                    assert!(w <= l.w as f32 || !l.text.contains(' '), "{topic:?}: {:?} is {w} px in {}", l.text, l.w);
                    assert!(l.x >= LEFT && l.x + l.w <= RIGHT, "{topic:?}: {:?} across", l.text);
                    assert!(l.y >= 100 && l.y + l.h <= 100 + s.h, "{topic:?}: {:?} out of its row", l.text);
                }
            }
        }
    }

    /// Current's two drawings stand side by side at one height, their captions under them; power's one has its
    /// caption beside it.
    #[test]
    fn the_drawings_have_their_places() {
        let dci = crate::app::help::of(Topic::Dci).unwrap();
        let s = set(&Kind::Figures(dci.figures), 0).unwrap();
        assert_eq!(s.figures.len(), 2);
        assert_eq!(s.figures[0].1, s.figures[1].1);
        assert!(s.figures[1].0 > s.figures[0].0 + 300);
        let power = crate::app::help::of(Topic::DcPower).unwrap();
        let s = set(&Kind::Figures(power.figures), 0).unwrap();
        assert_eq!(s.figures.len(), 1);
        let (w, _) = circuit::sizes(Topic::DcPower, "Load")[0];
        assert!(s.lines.iter().take(2).all(|l| l.x == LEFT + w + ONE_GAP), "the caption beside the drawing");
    }

    #[test]
    fn wrapping_breaks_between_words() {
        let lines = wrap("one two three four five six seven eight nine ten", 80, 16.0);
        assert!(lines.len() > 2);
        assert_eq!(lines.join(" "), "one two three four five six seven eight nine ten");
    }
}
