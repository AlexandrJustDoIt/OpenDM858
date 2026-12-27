// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The limit test as the app keeps it: the verdict on show, the sound it makes (`limit_sound.rs`), the steady verdict
//! that fills the Limits tab's lamp, the parts judged, and the tunes played. The test itself - on or off, and its
//! limits in the function's unit - is the core's (`CoreMeter::limits`), which judges every reading by it; this is what
//! the screen and the buzzer make of its verdicts.

use opendm858_dmm::core::limits::Limits;

use super::limit_sound::{LimitSound, LimitSounds, Parts, Tune};

/// The test as a new install has it: off, from 0 to 1 in the function's unit.
pub const START: Limits = Limits { on: false, lo: 0.0, hi: 1.0 };

pub struct LimitTest {
    /// The last verdict: PASS, FAIL, or none (off, or no reading).
    pub pass: Option<bool>,
    /// The test's sound as the settings set it, and where it stands.
    pub sound: LimitSound,
    pub(super) sounds: LimitSounds,
    /// The verdict on show has held for the steady time (the Limits tab's lamp fills); the parts judged since the
    /// readings started over, and the memory generation they belong to.
    pub held: bool,
    pub parts: Parts,
    pub(super) parts_gen: u64,
    /// The last tune the test played, and how many it has played: what the scripts check.
    pub last_tune: Option<Tune>,
    pub tunes_played: u32,
}

impl LimitTest {
    pub fn new() -> Self {
        Self {
            pass: None,
            sound: LimitSound::default(),
            sounds: LimitSounds::default(),
            held: false,
            parts: Parts::default(),
            parts_gen: 0,
            last_tune: None,
            tunes_played: 0,
        }
    }
}
