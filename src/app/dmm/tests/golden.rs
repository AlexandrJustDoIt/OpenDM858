// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The core's readings over fixed scenarios, on the simulated DM858 (`Profile::Dm858`: settling, noise, losses, its
//! rail) and the caller's clock: every function, autorange up and down, an overload, the filter, REL and dB, the
//! counters, a thermocouple, power.
//!
//! Each run checks what must hold of any stream of readings - one more `seq` each time without gaps, time never going
//! back, a measurement a finite number - and, with `OPEN_DM_GOLDEN_DIR` set, writes each scenario's readings and
//! statistics there, a line each with the values' bits, so two builds' runs can be compared exactly: a change that
//! is meant to keep the numbers keeps every file.

use std::fmt::Write as _;
use std::sync::Arc;

use opendm858_dmm::core::config::{FilterKind, FilterSpec};
use opendm858_dmm::core::instrument::{Command, Stepper};
use opendm858_dmm::core::memory::Memory;
use opendm858_dmm::core::Reading;
use opendm858_dmm::{Calculation, Function, Range, Rate};
use opendm858_hal::dm858::sensor::SensorType;
use opendm858_hal::dm858::sim::{Hum, Profile, SimConverter};

const MS: u64 = 1_000_000;

/// A step of a scenario: something done to the meter or its input, or time passing.
enum Step {
    Cmd(Command),
    /// An input of the function's (volts, amperes, ohms, farads, hertz, seconds; a thermocouple's hot junction in
    /// degrees C), from now on.
    Input(Function, f64),
    ColdJunction(f64),
    Run(u64),
}

use Step::{Cmd, ColdJunction, Input, Run};

/// The scenarios: a name, the simulator's seed, mains hum on DC volts or not, and the steps.
fn scenarios() -> Vec<(&'static str, u64, bool, Vec<Step>)> {
    let f = |f: Function| Cmd(Command::Function(f));
    vec![
        (
            "dcv-autorange",
            1,
            true,
            vec![
                Input(Function::Dcv, 0.05),
                Run(2000 * MS),
                Input(Function::Dcv, 5.0),
                Run(3000 * MS),
                Input(Function::Dcv, 50.0),
                Run(3000 * MS),
                Input(Function::Dcv, 0.5),
                Run(3000 * MS),
                Input(Function::Dcv, -0.002),
                Run(3000 * MS),
            ],
        ),
        (
            "dcv-overload-held",
            2,
            false,
            vec![
                Cmd(Command::Range(Range::Index(1))),
                Input(Function::Dcv, 0.5),
                Run(1500 * MS),
                Input(Function::Dcv, 1.5),
                Run(1500 * MS),
                Input(Function::Dcv, -0.9),
                Run(1500 * MS),
            ],
        ),
        (
            "dcv-rates",
            3,
            false,
            vec![
                Input(Function::Dcv, 1.234),
                Cmd(Command::Rate(Rate::Fast)),
                Run(1000 * MS),
                Cmd(Command::Rate(Rate::Slow)),
                Run(3000 * MS),
                Cmd(Command::Rate(Rate::Medium)),
                Run(1000 * MS),
            ],
        ),
        (
            "dcv-filter-rel-db",
            4,
            false,
            vec![
                Input(Function::Dcv, 0.7),
                Cmd(Command::Filter(FilterSpec { kind: FilterKind::Moving, count: 10, window_pct: Some(1.0) })),
                Run(2000 * MS),
                Cmd(Command::Rel(true)),
                Run(1000 * MS),
                Input(Function::Dcv, 0.75),
                Run(1000 * MS),
                Cmd(Command::Rel(false)),
                Cmd(Command::Calc(Calculation::Db)),
                Run(1000 * MS),
                Cmd(Command::Calc(Calculation::Dbm)),
                Run(1000 * MS),
                Cmd(Command::Calc(Calculation::None)),
                Cmd(Command::Filter(FilterSpec { kind: FilterKind::Repeating, count: 5, window_pct: None })),
                Run(2000 * MS),
            ],
        ),
        (
            "acv",
            5,
            false,
            vec![
                f(Function::Acv),
                Input(Function::Acv, 2.5),
                Run(3000 * MS),
                Input(Function::Acv, 120.0),
                Run(3000 * MS),
            ],
        ),
        (
            "dci",
            6,
            false,
            vec![
                f(Function::Dci),
                Input(Function::Dci, 0.0123),
                Run(3000 * MS),
                Input(Function::Dci, 0.0000456),
                Run(3000 * MS),
            ],
        ),
        ("aci", 7, false, vec![f(Function::Aci), Input(Function::Aci, 0.25), Run(4000 * MS)]),
        (
            "ohms",
            8,
            false,
            vec![
                f(Function::Ohm2),
                Input(Function::Ohm2, 47.0),
                Run(3000 * MS),
                Input(Function::Ohm2, 22_000.0),
                Run(4000 * MS),
                f(Function::Ohm4),
                Input(Function::Ohm4, 1.5),
                Run(3000 * MS),
            ],
        ),
        ("cap", 9, false, vec![f(Function::Cap), Input(Function::Cap, 100e-9), Run(6000 * MS)]),
        (
            "cont-diode",
            10,
            false,
            vec![
                f(Function::Cont),
                Input(Function::Cont, 3.0),
                Run(500 * MS),
                Input(Function::Cont, 900.0),
                Run(500 * MS),
                f(Function::Diode),
                Input(Function::Diode, 0.62),
                Run(1500 * MS),
            ],
        ),
        (
            "freq-period",
            11,
            false,
            vec![
                f(Function::Freq),
                Input(Function::Freq, 1000.0),
                Run(3000 * MS),
                f(Function::Period),
                Input(Function::Period, 0.002),
                Run(3000 * MS),
            ],
        ),
        (
            "thermocouple",
            12,
            false,
            vec![
                f(Function::Sensor),
                Cmd(Command::Sensor(SensorType::TcK)),
                ColdJunction(24.5),
                Input(Function::Sensor, 100.0),
                Run(4000 * MS),
                Input(Function::Sensor, 400.0),
                Run(4000 * MS),
            ],
        ),
        (
            "power",
            13,
            false,
            vec![
                f(Function::DcPower),
                Input(Function::Dcv, 12.0),
                Input(Function::Dci, 0.5),
                Run(4000 * MS),
                f(Function::AcPower),
                Input(Function::Acv, 230.0),
                Input(Function::Aci, 0.1),
                Run(4000 * MS),
            ],
        ),
    ]
}

/// One line of a reading: its sequence, times, conversions, configuration, value (bits too) and status.
fn line(r: &Reading) -> String {
    let aux = r.aux.map_or("-".to_string(), |a| format!("{:08x}", a.to_bits()));
    format!(
        "{} {} {} {} {} {:016x} {:.9e} {:08x} {aux}",
        r.seq,
        r.t_ns,
        r.aperture_ns,
        r.n,
        r.cfg.0,
        r.value.to_bits(),
        r.value,
        r.status.bits()
    )
}

#[test]
fn the_core_runs_its_scenarios_and_keeps_its_invariants() {
    let dir = std::env::var_os("OPEN_DM_GOLDEN_DIR").map(std::path::PathBuf::from);
    if let Some(d) = &dir {
        std::fs::create_dir_all(d).expect("the golden folder");
    }
    for (name, seed, hum, steps) in scenarios() {
        let mut sim = SimConverter::new(Profile::Dm858, seed);
        sim.set_noise(2e-6);
        if hum {
            sim.set_hum(Some(Hum { volts: 0.002, hz: 50.0, phase: 0.3 }));
        }
        let mut core = Stepper::new(sim, Default::default(), Arc::new(Memory::new(1 << 16))).expect("the simulator");
        let mut readings: Vec<Reading> = Vec::new();
        for step in steps {
            match step {
                Cmd(c) => core.apply(c).unwrap_or_else(|e| panic!("{name}: {e:?}")),
                Input(f, v) => {
                    let now = core.now();
                    core.instrument_mut().acquisition_mut().front_end_mut().set_input(f.wire(), v, now);
                }
                ColdJunction(c) => {
                    let now = core.now();
                    core.instrument_mut().acquisition_mut().front_end_mut().set_cold_junction(c, now);
                }
                Run(dt) => readings.extend(core.advance(dt).unwrap_or_else(|e| panic!("{name}: {e:?}"))),
            }
        }
        assert!(!readings.is_empty(), "{name}: no readings");
        for w in readings.windows(2) {
            assert_eq!(w[1].seq, w[0].seq + 1, "{name}: a gap or a repeat in the sequence");
            assert!(w[1].t_ns >= w[0].t_ns, "{name}: time went back at {}", w[1].seq);
        }
        for r in &readings {
            assert!(!r.is_measurement() || r.value.is_finite(), "{name}: {} is a measurement and not a number", r.seq);
        }
        if let Some(d) = &dir {
            let s = core.snapshot().stats;
            let mut out = String::new();
            for r in &readings {
                let _ = writeln!(out, "{}", line(r));
            }
            let _ = writeln!(
                out,
                "stats n={} mean={:016x} sdev={:016x} min={:016x} max={:016x} overloads={}",
                s.n(),
                s.mean().to_bits(),
                s.sdev().to_bits(),
                s.min().to_bits(),
                s.max().to_bits(),
                s.overloads
            );
            std::fs::write(d.join(format!("{name}.txt")), out).expect("a golden file");
        }
    }
}
