// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! `--ui-bench`: what the Slint UI's drawing costs on this machine.

use std::time::{Duration, Instant};

use opendm858_render::Rect;

use super::SlintView;
use crate::app::App;

/// Times the Slint UI on this machine, with no framebuffer: start-up, whole frames, and frames where the reading
/// changes (the value, the bar graph and the trend).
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
        if app.front.is_sim() {
            app.set_input(0.012345 + i as f64 * 0.0011);
        }
        app.measure();
        let t = Instant::now();
        let r = view.render(&app);
        part.push((t.elapsed(), area(&r)));
    }
    report("reading change", &part);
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
