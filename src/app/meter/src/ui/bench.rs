// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! `--ui-bench`: what the Slint UI's drawing costs on this machine.

use std::time::{Duration, Instant};

use opendm858_render::Rect;

use super::SlintView;
use crate::app::App;

/// Times the Slint UI on this machine, with no framebuffer: start-up, whole frames, frames where the reading changes
/// (the value, the bar graph and the trend) with what each part of them costs, the section alone in each view, and
/// the curtain.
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
    // the section alone, in each of its views it can show (the energy's on a power function, the 2ND's with one)
    for section in crate::app::Section::ALL {
        app.run(crate::app::Action::Section(section));
        if app.section_shown() != section {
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
    // fingers on the trend: each frame the chart looks a little elsewhere - a pan, a few columns at a time, or the
    // value axis zoomed by two fingers - over a minute of readings that scatter across it. Set (the chart drawn into
    // its band) and drawn by Slint, apart
    app.run(crate::app::Action::Section(crate::app::Section::Trend));
    for i in 0..700u32 {
        if app.meter.is_sim() {
            app.set_input(0.05 + 0.0004 * f64::from((i * 7919) % 13) - 0.0024);
        }
        app.measure();
    }
    view.render(&app);
    let width = view.ui.get_trend_points();
    for name in ["a pan", "a value zoom"] {
        let (mut set, mut draw, mut px) = (Duration::ZERO, Duration::ZERO, 0u64);
        for i in 0..rounds {
            if name == "a pan" {
                app.run(crate::app::Action::TrendPan { dx: if i % 2 == 0 { 3 } else { -2 }, width });
            } else {
                app.run(crate::app::Action::TrendValueZoom { zoom: 1.0 + 0.02 * f64::from(i % 20 + 1) });
            }
            let t = Instant::now();
            view.binding.push_part(&view.ui, &app, super::bind::Part::Rest);
            slint::platform::update_timers_and_animations();
            set += t.elapsed();
            let t = Instant::now();
            px += area(&view.draw());
            draw += t.elapsed();
        }
        println!(
            "ui-bench: the trend, {name} a frame: set in {:.2} ms, drawn in {:.2} ms, {} px",
            ms(set) / f64::from(rounds),
            ms(draw) / f64::from(rounds),
            px / u64::from(rounds)
        );
    }
    app.run(crate::app::Action::TrendLive);

    // hours of readings, as a long log has them - quiet stretches and ones that swing widely - and the spans over them:
    // to hours from seconds and back, a pinch through every span, a pan and a zoom
    {
        use crate::app::{Action, TrendSpan};
        let frame = |view: &mut SlintView, app: &App| {
            let t = Instant::now();
            view.binding.push_part(&view.ui, app, super::bind::Part::Rest);
            slint::platform::update_timers_and_animations();
            let set = t.elapsed();
            let t = Instant::now();
            view.draw();
            (set, t.elapsed())
        };
        let line = |what: &str, (set, draw): (Duration, Duration)| {
            println!("ui-bench:   {what}: set in {:.1} ms, drawn in {:.1} ms", ms(set), ms(draw));
        };
        // six hours at the fastest rate - most of the memory's million readings - from a simulated DM858 of its own,
        // whose noise makes the stretches: a hundred-thousandth of the 1 V range, then a tenth of it
        let mut app = App::start(
            crate::app::CoreMeter::stepped(opendm858_hal::dm858::sim::Profile::Dm858, crate::app::SIM_INPUT),
            None,
            crate::app::Clock::sim(crate::script::FRAME),
        );
        app.run(Action::Range(1));
        for (rate, hours) in [(opendm858_dmm::Rate::Fast, 6u64)] {
            app.run(Action::RateSet(rate));
            app.run(Action::TrendSpanSet(TrendSpan::S10));
            let t = Instant::now();
            for k in 0..hours * 4 {
                app.set_input(if k % 3 == 0 { -0.03 } else { 0.05 });
                let _ = app.set_noise(if k % 2 == 0 { 1e-5 } else { 0.1 });
                app.meter.advance(Duration::from_secs(900));
            }
            app.measure();
            view.render(&app);
            let n = app.meter.memory().span().len();
            println!(
                "ui-bench: the trend over {hours} h at {rate:?}: {n} readings, made in {:.1} s",
                t.elapsed().as_secs_f64()
            );
            for (from, to) in
                [(TrendSpan::S10, TrendSpan::H4), (TrendSpan::H4, TrendSpan::All), (TrendSpan::All, TrendSpan::S10)]
            {
                app.run(Action::TrendSpanSet(from));
                view.render(&app);
                app.run(Action::TrendSpanSet(to));
                line(&format!("{} to {}", from.label(), to.label()), frame(&mut view, &app));
            }
            // a pinch from 10 s through every span: a frame each
            let (mut set, mut draw) = (Duration::ZERO, Duration::ZERO);
            for span in TrendSpan::ALL {
                app.run(Action::TrendSpanSet(span));
                let (s, d) = frame(&mut view, &app);
                (set, draw) = (set + s, draw + d);
            }
            line("a pinch through every span, all of it", (set, draw));
            // over 4 h: a pan of 20 columns a frame and a zoom, ten frames each
            app.run(Action::TrendSpanSet(TrendSpan::H4));
            view.render(&app);
            let width = view.ui.get_trend_points();
            let (mut set, mut draw) = (Duration::ZERO, Duration::ZERO);
            for _ in 0..10 {
                app.run(Action::TrendPan { dx: 20, width });
                let (s, d) = frame(&mut view, &app);
                (set, draw) = (set + s, draw + d);
            }
            line("4 h, a pan a frame (of ten)", (set / 10, draw / 10));
            let (mut set, mut draw) = (Duration::ZERO, Duration::ZERO);
            for i in 0..10 {
                app.run(Action::TrendValueZoom { zoom: 1.1 + 0.1 * f64::from(i) });
                let (s, d) = frame(&mut view, &app);
                (set, draw) = (set + s, draw + d);
            }
            line("4 h, a zoom a frame (of ten)", (set / 10, draw / 10));
            // a pinch across from 4 h, smooth: the span 5 % shorter a frame, columns of another width each time
            app.trend.reset();
            view.render(&app);
            let (mut set, mut draw) = (Duration::ZERO, Duration::ZERO);
            for i in 1..=10 {
                app.run(Action::TrendZoom { seconds: 14400.0 * 0.95f64.powi(i), x: width / 2, width });
                let (s, d) = frame(&mut view, &app);
                (set, draw) = (set + s, draw + d);
            }
            line("4 h, a smooth pinch a frame (of ten)", (set / 10, draw / 10));
        }
    }

    // the curtain: the sheet coming down over the screen and the screen coming back, in one step each; a pane in
    // the messages' place; and a second of it open, the readings going on under it
    view.render(&app);
    let (mut opens, mut closes) = (Vec::new(), Vec::new());
    for _ in 0..10 {
        for times in [&mut opens, &mut closes] {
            app.run(crate::app::Action::CurtainToggle);
            let t = Instant::now();
            let r = view.render(&app);
            if std::env::var_os("OPEN_DM_BENCH_RECTS").is_some() {
                eprintln!("rects: {r:?}");
            }
            times.push((t.elapsed(), area(&r)));
        }
    }
    report("the curtain opens", &opens);
    report("the curtain closes", &closes);
    app.run(crate::app::Action::CurtainToggle);
    view.render(&app);
    let mut whole = Vec::new();
    for _ in 0..20 {
        view.redraw_all();
        let t = Instant::now();
        let r = view.render(&app);
        whole.push((t.elapsed(), area(&r)));
    }
    report("the curtain open, whole frame", &whole);
    let mut panes = Vec::new();
    for pane in crate::app::Pane::ALL.into_iter().cycle().take(20) {
        app.run(crate::app::Action::CurtainPane(pane));
        let t = Instant::now();
        let r = view.render(&app);
        panes.push((t.elapsed(), area(&r)));
    }
    report("the curtain, another pane", &panes);
    let mut open = Vec::new();
    for i in 0..rounds {
        if app.meter.is_sim() {
            app.set_input(0.052345 + i as f64 * 0.0011);
        }
        app.measure();
        let t = Instant::now();
        let r = view.render(&app);
        open.push((t.elapsed(), area(&r)));
    }
    report("the curtain open, a reading under it", &open);
    // the sheet under a finger: pulled down from the rail and back up, a step of the finger a frame of the sheet
    // alone (`View::sheet_frame`); the reading and the section have their own frames between them
    use crate::view::View;
    app.run(crate::app::Action::CurtainToggle);
    view.render(&app);
    app.animate = true;
    let steps = 16;
    let (mut down, mut up, mut by_height) = (Vec::new(), Vec::new(), Vec::new());
    app.run(crate::app::Action::CurtainPullStart(20));
    for (times, ys) in [(&mut down, (1..=steps).collect::<Vec<i16>>()), (&mut up, (1..steps).rev().collect())] {
        for i in ys {
            if app.meter.is_sim() {
                app.set_input(0.062345 + f64::from(i) * 0.0011);
            }
            app.run(crate::app::Action::CurtainPull(20 + i * (crate::app::SHEET as i16 / steps) - 8));
            // (a frame of everything first: the next is the sheet's alone, a step of the finger on)
            view.render(&app);
            app.run(crate::app::Action::CurtainPull(20 + i * (crate::app::SHEET as i16 / steps)));
            let t = Instant::now();
            let r = view.sheet_frame(&app).0;
            if std::env::var_os("OPEN_DM_BENCH_RECTS").is_some() {
                eprintln!("pulled to {}: {r:?}", app.curtain_reveal());
            }
            times.push((t.elapsed(), area(&r)));
            by_height.push((app.curtain_reveal(), t.elapsed()));
        }
    }
    app.run(crate::app::Action::CurtainPullEnd(false));
    view.render(&app);
    report("the curtain pulled down, a frame of it", &down);
    report("the curtain pulled up, a frame of it", &up);
    let line: Vec<String> = by_height.iter().map(|(h, t)| format!("{h}: {:.1}", ms(*t))).collect();
    println!("ui-bench:   by the lines of it in sight, ms: {}", line.join(", "));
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
