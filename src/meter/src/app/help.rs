// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! Help on current and on power, for someone who has never used the meter for them (design/demo/screen.js `ampsHelp`
//! and `powerHelp`): the circuit with the meter in it, drawn (ui/circuit.rs); why it goes there; the short circuit the
//! meter is across a source; the steps from switching off to the lead out of A; the limits and the fuse; the meter's
//! own drop; and for current how to read it without opening the circuit. Current's meter goes in either place - under
//! the load or over it, the same current all along; power's only between the load and GND, as LO is shared by the
//! volts and the amps. The figures are the DM858 data sheet's and docs/components/DCPower.md's (40 V, not for mains).

use super::wiring::Topic;
use opendm858_hal::dm858::model::ten_amps;

/// The drawings and what goes with them: the topic and the load's name (ui/circuit.rs draws them), a caption per
/// drawing (its title, its note), and the idea under them.
#[derive(Clone, Debug, PartialEq)]
pub struct Figures {
    pub topic: Topic,
    pub load: String,
    pub caps: Vec<(String, String)>,
    pub idea: String,
}

/// A topic's Help: its drawings, the warning, the steps, the limits (name, value, a note), the drop (a paragraph and
/// the data sheet's figures), the way without opening the circuit (current), a 4-20 mA sensor's loop (a sensor's
/// point popup).
#[derive(Clone, Debug, PartialEq)]
pub struct Help {
    pub figures: Figures,
    pub warn: String,
    pub steps: Vec<String>,
    pub limits: Vec<(String, String, String)>,
    pub drop: String,
    pub drops: Vec<(String, String)>,
    pub without: Option<String>,
    pub sensor_loop: Vec<String>,
}

/// The meter's own drop at the top of each current range, by the data sheet; the top range is the fuses'.
fn drops() -> Vec<(String, String)> {
    [
        ("100 \u{b5}A and 10 mA ranges", "Under 0.05 V"),
        ("1 mA and 100 mA ranges", "Under 0.5 V"),
        ("1 A range", "Under 0.01 V"),
        (if ten_amps() { "10 A range" } else { "3 A range" }, "Under 0.1 V"),
    ]
    .map(|(a, b)| (a.to_string(), b.to_string()))
    .to_vec()
}

fn limits(power: bool, ac: bool) -> Vec<(String, String, String)> {
    let mut l = Vec::new();
    if power {
        l.push(("Volts on HI", "Up to 40 V", "Past it the reading is OL"));
    }
    let (highest, fuse) = match (ten_amps(), ac) {
        (true, true) => ("10 A RMS", "10 A, 250 V, fast-blow"),
        (true, false) => ("10 A", "10 A, 250 V, fast-blow"),
        (false, true) => ("3 A RMS", "3.15 A, 250 V, fast-blow"),
        (false, false) => ("3 A", "3.15 A, 250 V, fast-blow"),
    };
    l.push(("Highest current", highest, ""));
    if ten_amps() {
        let above = if ac { "Above 7 A RMS" } else { "Above 7 A" };
        l.push((above, "30 s at a time", "Then 30 s with no current, to cool"));
    }
    l.extend([
        ("Fuse", fuse, "On the front panel; replace it with the same type only"),
        (if power { "Amps read 0 while current flows" } else { "Reads 0 while current flows" }, "Check the fuse", ""),
    ]);
    l.into_iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect()
}

/// Help on DC or AC current (`Topic::Dci`, `Topic::Aci`): `load` names the load in the drawings and `it` in the words
/// (a sensor's point: its sensor), `sensor_loop` adds a 4-20 mA sensor's loop.
pub fn current(topic: Topic, load: &str, it: &str, sensor_loop: bool) -> Help {
    let ac = topic == Topic::Aci;
    let rail = if ac { "V~" } else { "+V" };
    let lead = [
        "Move the red lead from HI to A. The black lead stays in LO.",
        "Open the circuit anywhere along the path whose current you want: unplug a wire, or free one end of a part.",
    ];
    let end = [
        "Switch off, take the leads away and close the circuit again.",
        "Put the red lead back in HI. Left in A, the next volts measurement would short what it touches.",
    ];
    let mut steps =
        vec![if ac { "Switch the circuit off; on mains, at its breaker." } else { "Switch the circuit off." }];
    steps.extend(lead);
    steps.extend(if ac {
        [
            "Red lead to one end, black lead to the other: with AC the way round makes no difference.",
            "Switch on and read: the current\u{2019}s RMS.",
        ]
    } else {
        [
            "Red lead to the end on the +V side, black lead to the end on the GND side. The meter now closes the \
             circuit.",
            "Switch on and read. A minus sign only means the leads are the other way round: nothing is harmed.",
        ]
    });
    steps.extend(end);
    let across = if ac { "a socket, a transformer or a supply" } else { "a battery, a supply or a socket" };
    let spark = if ac { "mains" } else { "a strong source" };
    Help {
        figures: Figures {
            topic,
            load: load.to_string(),
            caps: vec![
                (
                    format!("Between {it} and GND"),
                    if ac {
                        "All the current flows through the meter"
                    } else {
                        "In at A, out at LO: the meter closes the gap"
                    }
                    .to_string(),
                ),
                (
                    format!("Or between {rail} and {it}"),
                    "The same current flows all along: either place reads the same".to_string(),
                ),
            ],
            idea: format!(
                "A current has to flow through the meter to be read, so the meter goes into the circuit, not across \
                 it: open the circuit at one point and let the meter close the gap. Along one path the same current \
                 flows everywhere, so either side of {it} reads the same. This is called connecting it in series."
            ),
        },
        warn: format!(
            "In amps the meter is nearly a plain wire. Never put its leads across {across}: that is a short circuit \
             through the meter. The fuse blows, and {spark} can spark at the tips."
        ),
        steps: steps.into_iter().map(String::from).collect(),
        limits: limits(false, ac),
        drop:
            "The meter itself drops a little voltage, most at the top of a range, so in a circuit of a few volts the \
               current runs a little lower while it measures. A higher range drops less, for fewer digits: pick one on \
               the range button. At the top of each range, by the data sheet:"
                .to_string(),
        drops: drops(),
        without: Some(format!(
            "If a resistor of known value carries the current, read the volts across it in {} volts and divide by its \
             resistance: {} There is nothing to open, and no short circuit is possible.",
            if ac { "AC" } else { "DC" },
            if ac { "2.3 V across 10 \u{3a9} is 230 mA." } else { "0.47 V across 100 \u{3a9} is 4.7 mA." }
        )),
        sensor_loop: if sensor_loop && !ac {
            vec![
                "It sits in a loop with its supply, often 24 V, and sets the loop\u{2019}s current: 4 mA at the bottom \
                 of its scale, 20 mA at the top. Open the loop at one of its wires and put the meter in the gap, as \
                 above."
                    .to_string(),
                "Some sensors have TEST terminals for this: the meter across them reads the loop\u{2019}s current with \
                 the loop closed."
                    .to_string(),
                "Or keep the meter out of the loop: a 250 \u{3a9} resistor in it turns 4\u{2013}20 mA into \
                 1\u{2013}5 V. Set Reads to DC volts and give the points in volts; the supply needs 5 V to spare."
                    .to_string(),
            ]
        } else {
            Vec::new()
        },
    }
}

/// Help on DC power, DC power with the volts at the load, or AC power.
pub fn power(topic: Topic) -> Help {
    let ac = topic == Topic::AcPower;
    let sense = topic == Topic::DcPowerSense;
    let rail = if ac { "V~" } else { "+V" };
    let cap = if sense {
        (
            "The volts at the load".to_string(),
            "HI and SENSE HI on the load\u{2019}s own two ends: the meter\u{2019}s own drop between A and LO stays out \
             of the watts"
                .to_string(),
        )
    } else {
        (
            format!("Between the load and GND, HI on {rail}"),
            "The amps through A and LO, the volts from HI to LO: LO is shared, so this is the one place".to_string(),
        )
    };
    let idea = if sense {
        "As DC power, with the volts read at the load itself. Between A and LO the meter drops a little voltage, and \
         HI to LO would count it with the load\u{2019}s: HI and SENSE HI on the load\u{2019}s own ends read the \
         volts across the load alone, so the watts are the load\u{2019}s own."
            .to_string()
    } else {
        format!(
            "Power is volts times amps, and the meter reads both at once: the current through A and LO, in the \
             circuit as for {} current, and the volts from HI to LO. LO is shared by the two, so the meter goes \
             between the load and GND, never on the other side{}",
            if ac { "AC" } else { "DC" },
            if ac {
                ". The watts are the mean of volts times amps from instant to instant: the power the load really takes."
            } else {
                "."
            }
        )
    };
    let steps = vec![
        if ac {
            "Check the source: 40 V at most and isolated from mains, such as a low-voltage transformer\u{2019}s \
             output. Power reads no more, and is not for mains."
                .to_string()
        } else {
            "Check the supply: 40 V at most, a bench supply or a battery. Power reads no more, and is not for mains."
                .to_string()
        },
        "Switch the circuit off.".to_string(),
        if sense {
            "Volts at the load take four leads: one in HI, one in A and one in SENSE HI (red), one in LO (black)."
        } else {
            "Power takes three leads: one in HI and one in A (red), one in LO (black)."
        }
        .to_string(),
        "Open the circuit between the load and GND: unplug a wire, or free the load\u{2019}s GND end.".to_string(),
        "A to the load\u{2019}s free end, LO to the GND side. The meter now closes the circuit.".to_string(),
        if sense {
            "HI to the load\u{2019}s +V end, SENSE HI to its GND end: on the load\u{2019}s own terminals.".to_string()
        } else {
            format!("HI to the {rail} side, where the load\u{2019}s other end is.")
        },
        if sense {
            "Switch on, and tap SENSE in the reading card: lit, it reads the volts at the load."
        } else if ac {
            "Switch on and read: the watts, with the volts, the amps, the apparent power and the power factor."
        } else {
            "Switch on and read: the watts, with the volts and the amps beside them."
        }
        .to_string(),
        "Switch off, take the leads away and close the circuit again.".to_string(),
        "Take the lead out of A, so it is not taken for HI\u{2019}s next time.".to_string(),
    ];
    let drop = if sense {
        "This is what SENSE leaves out: the meter\u{2019}s own drop between A and LO, at the top of each range by the \
         data sheet:"
            .to_string()
    } else {
        format!(
            "Between A and LO the meter drops a little voltage itself, most at the top of a range, and HI to LO reads \
             it with the load\u{2019}s volts: the watts then hold the meter\u{2019}s own share, a few percent at low \
             volts. {}At the top of each range, by the data sheet:",
            if ac {
                "AC power cannot read the volts at the load: the converter SENSE uses cannot follow AC. "
            } else {
                "SENSE in the reading card leaves it out: see DC power, volts at the load. "
            }
        )
    };
    Help {
        figures: Figures { topic, load: "Load".to_string(), caps: vec![cap], idea },
        warn: format!(
            "Between A and LO the meter is nearly a plain wire. Never put those two across {}: that is a short \
             circuit through the meter, and the fuse blows. The volts go on HI, never on A.",
            if ac { "the source" } else { "a supply or a battery" }
        ),
        steps,
        limits: limits(true, ac),
        drop,
        drops: drops(),
        without: None,
        sensor_loop: Vec::new(),
    }
}

/// The topic's Help when it has its own page (current and power); the others keep their wiring.
pub fn of(topic: Topic) -> Option<Help> {
    match topic {
        Topic::Dci | Topic::Aci => Some(current(topic, "Load", "the load", false)),
        Topic::DcPower | Topic::DcPowerSense | Topic::AcPower => Some(power(topic)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Current's two places, power's one; power reads 40 V at most and says it is not for mains; the steps end with
    /// the lead out of A (current: back in HI).
    #[test]
    fn current_and_power_say_what_matters() {
        let dci = of(Topic::Dci).expect("DC current has its page");
        assert_eq!(dci.figures.caps.len(), 2);
        assert!(dci.figures.caps[1].0.contains("+V"));
        assert!(dci.steps.last().is_some_and(|s| s.contains("back in HI")));
        assert!(dci.without.is_some());
        let aci = of(Topic::Aci).expect("AC current has its page");
        assert!(aci.figures.caps[1].0.contains("V~"));
        for t in [Topic::DcPower, Topic::DcPowerSense, Topic::AcPower] {
            let h = of(t).expect("power has its page");
            assert_eq!(h.figures.caps.len(), 1, "{t:?}");
            assert!(h.steps[0].contains("40 V") && h.steps[0].contains("not for mains"), "{t:?}");
            assert!(h.steps.last().is_some_and(|s| s.contains("out of A")), "{t:?}");
            assert!(h.without.is_none());
        }
        assert!(of(Topic::Dcv).is_none());
        let sensor = current(Topic::Dci, "Pressure", "the sensor", true);
        assert_eq!(sensor.sensor_loop.len(), 3);
        assert!(sensor.figures.caps[0].0.contains("the sensor"));
    }
}
