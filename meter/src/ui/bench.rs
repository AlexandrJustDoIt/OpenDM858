// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! `--ui-bench`: what the Slint UI's drawing costs on this machine.

use std::time::{Duration, Instant};

use opendm858_render::Rect;

use super::SlintView;
use crate::app::App;

/// Times the Slint UI on this machine, with no framebuffer: start-up, whole frames, frames where the reading changes
/// (the value, the bar graph and the trend) with what each part of them costs, and the section alone in each view.
pub fn bench(mut app: App) {
    let t0 = Instant::now();
    let mut view = SlintView::new(false).unwrap_or_else(|e| {
        eprintln!("opendm858: {e}");
        std::process::exit(2);
    });
    let created = t0.elapsed();
    let t1 = Instant::now();
    view.render(&app);
    println!("ui-bench: UI created in {:.1} ms, first frame in {:.1} ms", ms(created), ms(t1.elapsed()));

    let mut full = Vec::new();
    for _ in 0..20 {
        view.redraw_all();
        let t = Instant::now();
        let r = view.render(&app);
        full.push((t.elapsed(), area(&r)));
    }
    report("whole frame", &full);

    let mut part = Vec::new();
    for i in 0..60 {
        if app.meter.is_sim() {
            app.set_input(0.012345 + i as f64 * 0.0011);
        }
        app.measure();
        let t = Instant::now();
        let r = view.render(&app);
        part.push((t.elapsed(), area(&r)));
    }
    report("reading change", &part);

    // where a reading change's time goes: each part's properties set (the section's with its chart drawn) and its
    // drawing by Slint
    let mut cost = [(Duration::ZERO, Duration::ZERO, 0u64); 3];
    let rounds = 60u32;
    for i in 0..rounds {
        if app.meter.is_sim() {
            app.set_input(0.022345 + i as f64 * 0.0011);
        }
        app.measure();
        app.take_bar();
        for (part, c) in super::bind::Part::ALL.into_iter().zip(&mut cost) {
            let t = Instant::now();
            view.binding.push_part(&view.ui, &app, part);
            slint::platform::update_timers_and_animations();
            c.0 += t.elapsed();
            let t = Instant::now();
            c.2 += area(&view.draw());
            c.1 += t.elapsed();
        }
    }
    for (name, (set, draw, px)) in ["the reading", "the bar graph", "the section"].into_iter().zip(cost) {
        println!(
            "ui-bench:   {name}: set in {:.2} ms, drawn in {:.2} ms, {} px",
            ms(set) / f64::from(rounds),
            ms(draw) / f64::from(rounds),
            px / u64::from(rounds)
        );
    }
    // the section alone, in each of its views
    for section in crate::app::Section::ALL {
        app.run(crate::app::Action::Section(section));
        if app.section != section {
            continue;
        }
        view.render(&app);
        let mut alone = Vec::new();
        for i in 0..rounds {
            if app.meter.is_sim() {
                app.set_input(0.042345 + i as f64 * 0.0011);
            }
            app.measure();
            let t = Instant::now();
            view.binding.push_part(&view.ui, &app, super::bind::Part::Rest);
            let r = view.draw();
            alone.push((t.elapsed(), area(&r)));
        }
        report(&format!("the section alone, {}", section.word()), &alone);
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

fn area(r: &[Rect]) -> u64 {
    r.iter().map(|r| (r.w * r.h) as u64).sum()
}

fn report(what: &str, t: &[(Duration, u64)]) {
    let mut d: Vec<Duration> = t.iter().map(|x| x.0).collect();
    d.sort();
    let px = t.iter().map(|x| x.1).sum::<u64>() / t.len().max(1) as u64;
    println!(
        "ui-bench: {what}: min {:.2} ms, median {:.2} ms, max {:.2} ms, {px} px/frame ({} frames)",
        ms(d[0]),
        ms(d[d.len() / 2]),
        ms(d[d.len() - 1]),
        d.len()
    );
}
