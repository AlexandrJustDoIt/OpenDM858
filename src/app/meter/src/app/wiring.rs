// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Connections: what goes on the meter's binding posts, drawn by one widget wherever the meter shows how to wire
//! something - a calibration step, power's calibration steps, Help's pages. A wiring names its parts (a calibrator, a
//! supply, a load, a resistor, a capacitor, a diode), where each stands and its terminals, the leads between the posts
//! and them - each as the path it takes, a turn at each point - and the steps to follow, numbered. All of it on a grid
//! of the posts: columns at the input posts (A 0, LO 1, HI 2), rows down from the sense pair (0) and the input posts
//! (1), the parts below. `ui::wiring` lays it out in pixels; the widget draws what it is given.
//!
//! Each wiring is routed by hand, so that no two leads cross: a part with two ends lies under its posts; a 4-wire part
//! takes its sense leads down between the input posts; a circuit in series stands its parts upright, its plus side a
//! bus along the foot.

use opendm858_dmm::Function;

use super::calibration::{CalRange, PowerJob};

/// The columns of the input posts, and the rows of the sense pair and of the input posts.
const A: f32 = 0.0;
const LO: f32 = 1.0;
const HI: f32 = 2.0;
const SENSE: f32 = 0.0;
const INPUT: f32 = 1.0;

const PLUS: &str = "+";
const MINUS: &str = "\u{2212}";

/// A binding post, as the panel has them: the sense pair over the input's, its first place empty; A, LO, HI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Post {
    SenseLo,
    SenseHi,
    A,
    Lo,
    Hi,
}

impl Post {
    pub const ALL: [Post; 5] = [Post::SenseLo, Post::SenseHi, Post::A, Post::Lo, Post::Hi];

    /// Where it stands: its column and its row.
    pub const fn at(self) -> (f32, f32) {
        match self {
            Post::SenseLo => (LO, SENSE),
            Post::SenseHi => (HI, SENSE),
            Post::A => (A, INPUT),
            Post::Lo => (LO, INPUT),
            Post::Hi => (HI, INPUT),
        }
    }

    /// Its legend.
    pub const fn word(self) -> &'static str {
        match self {
            Post::SenseLo | Post::Lo => "LO",
            Post::SenseHi | Post::Hi => "HI",
            Post::A => "A",
        }
    }

    /// Red, as HI and A are; LO is black.
    pub const fn red(self) -> bool {
        matches!(self, Post::SenseHi | Post::A | Post::Hi)
    }
}

/// What a part is, as the widget draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartKind {
    /// An instrument or a source - a calibrator, a supply, a thermocouple: a box, its name inside, its terminals on
    /// its edge.
    Source,
    /// A resistor or a load: the IEC box, lying or upright.
    Resistor,
    /// A capacitor: its two plates, the box's ends.
    Capacitor,
    /// A diode: its body, the band at its cathode (its left end).
    Diode,
}

/// Where a part's name goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    /// Inside its box: at the foot, or in the middle of an upright one.
    Inside,
    /// Under it, centred.
    Below,
    /// At its left, ending there.
    Left,
}

/// A lead's look: a test lead, red or black; a sense lead, thin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lead {
    Red,
    Black,
    SenseRed,
    SenseBlack,
}

/// A part: what it is, its name, its box (left, top, width, height), where its name goes, and its terminals - where
/// each is, the lead that ends there, and its sign (a source's: `+`, `-`, or none).
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: PartKind,
    pub name: String,
    pub at: (f32, f32, f32, f32),
    pub label: Label,
    pub pins: Vec<(f32, f32, Lead, &'static str)>,
}

/// A lead: its look, and its path - a turn at each point - from a post's centre or a part's end to a part's end.
#[derive(Clone, Debug, PartialEq)]
pub struct Wire {
    pub lead: Lead,
    pub path: Vec<(f32, f32)>,
}

/// A wiring: its parts, its leads, the dots where three leads meet, and the steps, numbered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wiring {
    pub parts: Vec<Part>,
    pub wires: Vec<Wire>,
    pub dots: Vec<(f32, f32, Lead)>,
    pub steps: Vec<String>,
}

impl Wiring {
    /// A lead starts or ends on `post`.
    pub fn uses(&self, post: Post) -> bool {
        let at = post.at();
        self.wires.iter().any(|w| w.path.first() == Some(&at) || w.path.last() == Some(&at))
    }

    fn with_steps(mut self, steps: &[&str]) -> Self {
        self.steps = steps.iter().map(|s| s.to_string()).collect();
        self
    }
}

/// A source on two posts, lying under them: its plus under the column `plus`, its minus under `minus`; `signed`, its
/// terminals marked + and - (an AC source's are not).
fn source(name: &str, plus: f32, minus: f32, signed: bool) -> Wiring {
    let top = 2.2;
    let (l, r) = (plus.min(minus) - 0.45, plus.max(minus) + 0.45);
    let (p, m) = if signed { (PLUS, MINUS) } else { ("", "") };
    Wiring {
        parts: vec![Part {
            kind: PartKind::Source,
            name: name.into(),
            at: (l, top, r - l, 0.8),
            label: Label::Inside,
            pins: vec![(plus, top, Lead::Red, p), (minus, top, Lead::Black, m)],
        }],
        wires: vec![
            Wire { lead: Lead::Red, path: vec![(plus, INPUT), (plus, top)] },
            Wire { lead: Lead::Black, path: vec![(minus, INPUT), (minus, top)] },
        ],
        ..Wiring::default()
    }
}

/// A part with two ends across HI and LO, lying under them between their leads: a resistor, a capacitor, a diode (its
/// cathode at LO).
fn across(kind: PartKind, name: &str) -> Wiring {
    let y = 2.5;
    let (half, h) = match kind {
        PartKind::Capacitor => (0.07, 0.34),
        PartKind::Diode => (0.22, 0.2),
        _ => (0.25, 0.2),
    };
    let (l, r) = (1.5 - half, 1.5 + half);
    Wiring {
        parts: vec![Part {
            kind,
            name: name.into(),
            at: (l, y - h / 2.0, r - l, h),
            label: Label::Below,
            pins: Vec::new(),
        }],
        wires: vec![
            Wire { lead: Lead::Black, path: vec![(LO, INPUT), (LO, y), (l, y)] },
            Wire { lead: Lead::Red, path: vec![(HI, INPUT), (HI, y), (r, y)] },
        ],
        ..Wiring::default()
    }
}

/// A four-terminal resistor: its current ends on HI and LO, its sense taps - inside them - on the sense pair, their
/// leads down between the input posts.
fn four_wire(name: &str) -> Wiring {
    let y = 2.8;
    let (l, r, top) = (1.25, 1.75, y - 0.1);
    Wiring {
        parts: vec![Part {
            kind: PartKind::Resistor,
            name: name.into(),
            at: (l, top, r - l, 0.2),
            label: Label::Below,
            pins: Vec::new(),
        }],
        wires: vec![
            Wire { lead: Lead::Black, path: vec![(LO, INPUT), (LO, y), (l, y)] },
            Wire { lead: Lead::Red, path: vec![(HI, INPUT), (HI, y), (r, y)] },
            Wire { lead: Lead::SenseBlack, path: vec![(LO, SENSE), (1.36, SENSE), (1.36, top)] },
            Wire { lead: Lead::SenseRed, path: vec![(HI, SENSE), (1.64, SENSE), (1.64, top)] },
        ],
        ..Wiring::default()
    }
}

/// A circuit the meter's current path goes into: a source's plus through a load into A, out of LO back to the source.
/// The load stands under A, the source under LO - its minus up to LO, its plus at the foot on a bus to the load's other
/// end. `volts`: HI on the bus too (power's volts); `sense`: Sense HI on the load's end at A (power's volts at the
/// load).
fn series(source_name: &str, signed: bool, volts: bool, sense: bool) -> Wiring {
    let (top, load_foot, source_foot, bus) = (2.3, 3.0, 3.25, 3.65);
    let (p, m) = if signed { (PLUS, MINUS) } else { ("", "") };
    let mut w = Wiring {
        parts: vec![
            Part {
                kind: PartKind::Resistor,
                name: "Load".into(),
                at: (A - 0.1, top, 0.2, load_foot - top),
                label: Label::Left,
                pins: Vec::new(),
            },
            Part {
                kind: PartKind::Source,
                name: source_name.into(),
                at: (LO - 0.4, top, 0.8, source_foot - top),
                label: Label::Inside,
                pins: vec![(LO, top, Lead::Black, m), (LO, source_foot, Lead::Red, p)],
            },
        ],
        wires: vec![
            Wire { lead: Lead::Red, path: vec![(A, INPUT), (A, top)] },
            Wire { lead: Lead::Black, path: vec![(LO, INPUT), (LO, top)] },
            Wire { lead: Lead::Red, path: vec![(A, load_foot), (A, bus), (LO, bus), (LO, source_foot)] },
        ],
        ..Wiring::default()
    };
    if volts {
        w.wires.push(Wire { lead: Lead::Red, path: vec![(HI, INPUT), (HI, bus), (LO, bus)] });
        w.dots.push((LO, bus, Lead::Red));
    }
    if sense {
        // between the two rows of posts, over the input posts' legends, then down between A's lead and LO's
        let (between, tap) = (0.37, top - 0.22);
        let path = vec![(HI, SENSE), (HI, between), (0.5, between), (0.5, tap), (A, tap)];
        w.wires.push(Wire { lead: Lead::SenseRed, path });
        w.dots.push((A, tap, Lead::Red));
    }
    w
}

/// A range's zero: the input shorted where the zero is no volts or no ohms - HI and LO together, a 4-wire range's four
/// posts at one point - and nothing on the posts where it is no current or no capacitance. An open input is no 0 V: the
/// leakage of its circuits through its 10 MOhm makes some tenths of a millivolt.
pub fn zero(at: CalRange) -> Wiring {
    use Function as F;
    let y = 2.2;
    let short = |sense: bool| {
        let mut w = Wiring {
            wires: vec![
                Wire { lead: Lead::Red, path: vec![(HI, INPUT), (HI, y), (1.5, y)] },
                Wire { lead: Lead::Black, path: vec![(LO, INPUT), (LO, y), (1.5, y)] },
            ],
            dots: vec![(1.5, y, Lead::Red)],
            ..Wiring::default()
        };
        if sense {
            // each sense lead down onto its own side of the short: the dots where three leads meet, none where two do
            w.wires.push(Wire { lead: Lead::SenseBlack, path: vec![(LO, SENSE), (1.36, SENSE), (1.36, y)] });
            w.wires.push(Wire { lead: Lead::SenseRed, path: vec![(HI, SENSE), (1.64, SENSE), (1.64, y)] });
            w.dots = vec![(1.36, y, Lead::Black), (1.64, y, Lead::Red)];
        }
        w
    };
    match at.function {
        F::Dci | F::Aci => {
            Wiring::default().with_steps(&["Take every lead out of A and LO", "No current flows: that is the zero"])
        }
        F::Cap => {
            Wiring::default().with_steps(&["Take the leads out of HI and LO", "Nothing on them: that is the zero"])
        }
        F::Ohm4 => short(true).with_steps(&[
            "Short HI, LO, SENSE HI and SENSE LO together at one point",
            "Not open: an open input is no zero",
        ]),
        F::Ohm2 | F::Cont => short(false).with_steps(&[
            "Short HI to LO: a short wire, or the two leads clipped together",
            "Not open: an open input is no zero",
        ]),
        _ => short(false).with_steps(&[
            "Short HI to LO: a short wire, or the two leads clipped together",
            "Or the calibrator at 0 V, its leads on HI and LO",
            "Not open: an open input reads its own leakage, some tenths of a mV, not 0 V",
        ]),
    }
}

/// How a range's zero is made, in a line: what goes on the posts, then MEASURE.
pub fn zero_hint(at: CalRange) -> &'static str {
    use Function as F;
    match at.function {
        F::Dci | F::Aci => "Nothing on A and LO, then MEASURE",
        F::Cap => "Nothing on HI and LO, then MEASURE",
        F::Ohm4 => "All four posts shorted together, then MEASURE",
        _ => "Short HI to LO, then MEASURE: an open input is no 0 V",
    }
}

/// The guided calibration step's: the reference on the posts its function reads through - a calibrator's volts or
/// current, a reference resistor (2- or 4-wire) or capacitor; `truth`, its true value once typed.
pub fn calibrating(at: CalRange, truth: Option<&str>) -> Wiring {
    use Function as F;
    let ac = matches!(at.function, F::Acv | F::Aci);
    let take = |what: &str| match truth {
        Some(t) => format!("Take a {what} of {t}"),
        None => format!("Take a {what}; type its value below"),
    };
    let set = match truth {
        Some(t) => {
            let kind = match at.function {
                F::Acv | F::Aci => " AC at 1 kHz",
                F::Dcv | F::Dci => " DC",
                _ => "",
            };
            format!("Set the calibrator to {t}{kind} and turn its output on")
        }
        None => "Set the calibrator to a steady value and turn its output on".to_string(),
    };
    let (mut w, steps) = match at.function {
        F::Dci | F::Aci => (
            source("Calibrator", A, LO, !ac),
            vec![
                "Red lead from the calibrator\u{2019}s current output to A".to_string(),
                "Black lead from the calibrator\u{2019}s LO to LO".to_string(),
                set,
            ],
        ),
        F::Ohm2 | F::Cont => (
            across(PartKind::Resistor, "Reference resistor"),
            vec![
                take("reference resistor"),
                "Red lead from one of its ends to HI, black lead from the other to LO".to_string(),
                "Keep the leads short: their resistance adds to it".to_string(),
            ],
        ),
        F::Ohm4 => (
            four_wire("Reference resistor"),
            vec![
                take("four-terminal reference resistor"),
                "Its current terminals to HI (red) and LO (black)".to_string(),
                "Its sense terminals to SENSE HI and SENSE LO".to_string(),
            ],
        ),
        F::Cap => (
            across(PartKind::Capacitor, "Reference capacitor"),
            vec![
                take("reference capacitor"),
                "Red lead from one of its ends to HI, black lead from the other to LO".to_string(),
                "Nothing else on the leads".to_string(),
            ],
        ),
        _ => (
            source("Calibrator", HI, LO, !ac),
            vec![
                "Red lead from the calibrator\u{2019}s HI to HI".to_string(),
                "Black lead from the calibrator\u{2019}s LO to LO".to_string(),
                set,
            ],
        ),
    };
    w.steps = steps;
    w
}

/// Power's calibration steps: nothing on the posts for the zeros; a supply on HI and LO for the volts' scale; a supply,
/// a load and A in series for AD2's reference ratio.
pub fn power_step(job: PowerJob) -> Wiring {
    match job {
        PowerJob::Zeros => Wiring::default()
            .with_steps(&["Take every lead out of the posts", "The meter takes its zeros with nothing on them"]),
        PowerJob::Volts => source("Supply", HI, LO, true).with_steps(&[
            "Red lead from the supply\u{2019}s + to HI",
            "Black lead from the supply\u{2019}s \u{2212} to LO",
            "A steady 1 V to 40 V",
        ]),
        PowerJob::Ratio => series("Supply", true, false, false).with_steps(&[
            "The supply\u{2019}s + to the load",
            "The load\u{2019}s other end to A",
            "LO to the supply\u{2019}s \u{2212}",
            "A steady 0.1 A to 10 A",
        ]),
    }
}

/// Help's connections: a page each, how to wire a function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Dcv,
    Acv,
    Freq,
    Dci,
    Aci,
    Ohm2,
    Cont,
    Ohm4,
    Cap,
    Diode,
    Thermocouple,
    Rtd,
    Rtd4,
    DcPower,
    DcPowerSense,
    AcPower,
}

impl Topic {
    pub const ALL: [Topic; 16] = [
        Topic::Dcv,
        Topic::Acv,
        Topic::Freq,
        Topic::Dci,
        Topic::Aci,
        Topic::Ohm2,
        Topic::Cont,
        Topic::Ohm4,
        Topic::Cap,
        Topic::Diode,
        Topic::Thermocouple,
        Topic::Rtd,
        Topic::Rtd4,
        Topic::DcPower,
        Topic::DcPowerSense,
        Topic::AcPower,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Topic::Dcv => "DC volts",
            Topic::Acv => "AC volts",
            Topic::Freq => "Frequency and period",
            Topic::Dci => "DC current",
            Topic::Aci => "AC current",
            Topic::Ohm2 => "Resistance, 2-wire",
            Topic::Cont => "Continuity",
            Topic::Ohm4 => "Resistance, 4-wire",
            Topic::Cap => "Capacitance",
            Topic::Diode => "Diode",
            Topic::Thermocouple => "Temperature, thermocouple",
            Topic::Rtd => "Temperature, RTD or thermistor",
            Topic::Rtd4 => "Temperature, RTD or thermistor, 4-wire",
            Topic::DcPower => "DC power",
            Topic::DcPowerSense => "DC power, volts at the load",
            Topic::AcPower => "AC power",
        }
    }

    /// The word scripts use: `help/dcv`.
    pub const fn word(self) -> &'static str {
        match self {
            Topic::Dcv => "dcv",
            Topic::Acv => "acv",
            Topic::Freq => "freq",
            Topic::Dci => "dci",
            Topic::Aci => "aci",
            Topic::Ohm2 => "res2",
            Topic::Cont => "cont",
            Topic::Ohm4 => "res4",
            Topic::Cap => "cap",
            Topic::Diode => "diode",
            Topic::Thermocouple => "tc",
            Topic::Rtd => "rtd",
            Topic::Rtd4 => "rtd4",
            Topic::DcPower => "dcpower",
            Topic::DcPowerSense => "dcpower-sense",
            Topic::AcPower => "acpower",
        }
    }

    /// The posts it takes, as Help's list says them.
    pub const fn posts(self) -> &'static str {
        match self {
            Topic::Dci | Topic::Aci => "A and LO, in the circuit",
            Topic::Ohm4 | Topic::Rtd4 => "HI and LO, and the sense pair",
            Topic::DcPower | Topic::AcPower => "HI, LO and A",
            Topic::DcPowerSense => "HI, LO, A and SENSE HI",
            _ => "HI and LO",
        }
    }

    pub fn wiring(self) -> Wiring {
        match self {
            Topic::Dcv => source("What you measure", HI, LO, true).with_steps(&[
                "Red lead from HI to its + side",
                "Black lead from LO to its \u{2212} side",
                "A minus sign on the reading: the other way round",
            ]),
            Topic::Acv => source("What you measure", HI, LO, false)
                .with_steps(&["Red lead from HI, black lead from LO", "Across the two points you measure"]),
            Topic::Freq => source("The signal", HI, LO, false)
                .with_steps(&["Red lead from HI to the signal", "Black lead from LO to its ground"]),
            Topic::Dci => series("Supply", true, false, false).with_steps(&[
                "Open the circuit where the current is to be read",
                "Red lead from A to the side the current comes from",
                "Black lead from LO to the side it goes on to",
            ]),
            Topic::Aci => series("AC source", false, false, false).with_steps(&[
                "Open the circuit where the current is to be read",
                "Red lead from A to one side, black lead from LO to the other",
            ]),
            Topic::Ohm2 => across(PartKind::Resistor, "Resistor").with_steps(&[
                "Nothing powered: switch the circuit off first",
                "Red lead from HI to one end, black lead from LO to the other",
            ]),
            Topic::Cont => across(PartKind::Resistor, "What you check").with_steps(&[
                "Nothing powered: switch the circuit off first",
                "Red lead from HI and black lead from LO to the two points",
                "It beeps when they are joined",
            ]),
            Topic::Ohm4 => four_wire("Resistor").with_steps(&[
                "Red lead from HI and black lead from LO to its ends",
                "SENSE HI and SENSE LO to it, inside those",
                "The leads\u{2019} own resistance drops out",
            ]),
            Topic::Cap => across(PartKind::Capacitor, "Capacitor").with_steps(&[
                "Discharge it first",
                "Red lead from HI to its + side, black lead from LO to its \u{2212} side",
            ]),
            Topic::Diode => across(PartKind::Diode, "Diode").with_steps(&[
                "Red lead from HI to the anode",
                "Black lead from LO to the cathode, the end with the band",
                "Turned round, it reads open",
            ]),
            Topic::Thermocouple => source("Thermocouple", HI, LO, true).with_steps(&[
                "Its + leg to HI, its \u{2212} leg to LO",
                "The meter reads its own temperature at the posts: the cold end",
            ]),
            Topic::Rtd => across(PartKind::Resistor, "RTD or thermistor").with_steps(&[
                "One end to HI, the other to LO",
                "2-wire in the sensor's settings: keep the leads short",
            ]),
            Topic::Rtd4 => four_wire("RTD or thermistor").with_steps(&[
                "Red lead from HI and black lead from LO to its ends",
                "SENSE HI and SENSE LO to it, inside those",
                "4-wire in the sensor's settings: the leads\u{2019} resistance drops out",
            ]),
            Topic::DcPower => series("Supply", true, true, false).with_steps(&[
                "The supply\u{2019}s + to the load and to HI",
                "The load\u{2019}s other end to A",
                "LO to the supply\u{2019}s \u{2212}",
            ]),
            Topic::DcPowerSense => series("Supply", true, true, true).with_steps(&[
                "The supply\u{2019}s + to the load and to HI",
                "The load\u{2019}s other end to A, LO to the supply\u{2019}s \u{2212}",
                "SENSE HI to the load\u{2019}s end at A",
                "SENSE on in the reading card: the volts are read at the load",
            ]),
            Topic::AcPower => series("AC source", false, true, false).with_steps(&[
                "The source to the load and to HI",
                "The load\u{2019}s other end to A",
                "LO to the source\u{2019}s other side",
            ]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every lead runs straight - a turn at each point - and starts on a post or a part; the posts lit are those a
    /// lead ends on.
    #[test]
    fn every_lead_runs_straight_from_a_post() {
        let mut all: Vec<Wiring> = Topic::ALL.iter().map(|t| t.wiring()).collect();
        all.extend(PowerJob::ALL.map(power_step));
        for w in &all {
            for wire in &w.wires {
                assert!(wire.path.len() >= 2, "{wire:?}");
                for pair in wire.path.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    assert!(a.0 == b.0 || a.1 == b.1, "a slanted run: {wire:?}");
                }
            }
        }
        let dcv = Topic::Dcv.wiring();
        assert!(dcv.uses(Post::Hi) && dcv.uses(Post::Lo) && !dcv.uses(Post::A) && !dcv.uses(Post::SenseLo));
        let sense = Topic::DcPowerSense.wiring();
        assert!(sense.uses(Post::A) && sense.uses(Post::SenseHi) && !sense.uses(Post::SenseLo));
        assert!(Topic::Ohm4.wiring().uses(Post::SenseHi));
        assert!(Topic::Rtd4.wiring().uses(Post::SenseHi) && Topic::Rtd4.wiring().uses(Post::SenseLo));
        assert!(power_step(PowerJob::Zeros).wires.is_empty());
    }
}
