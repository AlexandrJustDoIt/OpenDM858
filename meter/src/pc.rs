// SPDX-License-Identifier: GPL-2.0-or-later

//! The meter on a PC: the same app, the same Slint screen, the same web page and SCPI servers as on the meter, with
//! a simulated input that can drift, get noise, go open or touch (continuity).
//!
//!   opendm858 --serve [PORT]   headless: the web page on PORT (default 8080), SCPI on 5025, VXI-11 on 111/1024
//!   opendm858 --window         the preview window (built with `--features desktop`): the screen and the front
//!                              panel under it; the web page and SCPI as with --serve
//!
//! In the window the mouse is a finger on the screen and presses the panel's keys; the PC keyboard is listed in
//! [`HELP`].

use std::time::{Duration, Instant};

use crate::app::{Action, App, Clock};

use crate::ui::layout::{H, W};
use crate::view::View;
use crate::{make_app, make_view, HwOpts, NetOpts};

pub const HELP: &str = "\
OpenDM858 on the PC
  mouse      click = tap, drag = a finger, wheel = zoom (the chart)
  panel      click the keys under the screen (SHIFT latches, the dots are the LEDs)
  arrows     UP/DOWN/LEFT/RIGHT keys     Enter = OK     Esc/Backspace = BACK     Tab = SHIFT
  F1 HELP  F2 SAVE  F3 MATH  F4 TRIG  F5 UTILITY  F6 MEAS  F7 2ND  F8 AUTO  Space = RUN/HOLD  F12 = screenshot
  input      PageUp/PageDown x10 /10,  + / -  +-1 %,  Shift+- = sign,  W = drift,  N = noise
  probes     O = open (OL), C held = touching (continuity: try quick taps)
";

/// The simulated input: a base value, a slow drift and noise on top, the probes open or touching.
pub struct SimInput {
    pub base: f64,
    pub drift: bool,
    pub noise: bool,
    pub open: bool,
    pub touch: bool,
    seed: u64,
    t0: Instant,
}

/// What the simulated input's controls do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SimCtl {
    Div10,
    Down,
    Up,
    Mul10,
    Negate,
    Drift,
    Noise,
    /// The probes apart: the input reads open (OL).
    Open,
    /// The probes touching while held: a short of 50 mOhm.
    Touch,
}

impl SimInput {
    pub fn new(base: f64) -> Self {
        Self { base, drift: true, noise: true, open: false, touch: false, seed: 0x2545_f491_4f6c_dd1d, t0: Instant::now() }
    }

    fn rand(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }

    pub fn value(&mut self) -> f64 {
        if self.touch {
            return 0.05 + 0.02 * self.rand().abs();
        }
        if self.open {
            return 1e12;
        }
        let t = self.t0.elapsed().as_secs_f64();
        let mut v = self.base;
        if self.drift {
            v *= 1.0 + 0.02 * (t * std::f64::consts::TAU / 12.0).sin() + 0.005 * (t * std::f64::consts::TAU / 1.7).sin();
        }
        if self.noise {
            // a sum of three uniforms: close enough to a Gaussian for the histogram
            let g = (self.rand() + self.rand() + self.rand()) / 3.0;
            v += self.base.abs().max(1e-6) * 0.002 * g;
        }
        v
    }

    pub fn apply(&mut self, c: SimCtl) {
        match c {
            SimCtl::Div10 => self.base /= 10.0,
            SimCtl::Mul10 => self.base *= 10.0,
            SimCtl::Down => self.base *= 0.99,
            SimCtl::Up => self.base *= 1.01,
            SimCtl::Negate => self.base = -self.base,
            SimCtl::Drift => self.drift = !self.drift,
            SimCtl::Noise => self.noise = !self.noise,
            SimCtl::Open => self.open = !self.open,
            SimCtl::Touch => {}
        }
    }
}

/// The panel's state as the PC keeps it: SHIFT latched, SINGLE armed.
#[derive(Default)]
pub struct Panel {
    pub shift: bool,
    pub single: bool,
}

impl Panel {
    /// A front-panel key, through the meter's own mapping (with SHIFT).
    pub fn key(&mut self, app: &mut App, code: u8) {
        use opendm858_hal::dm858::panel::{get_group, Frame};
        if let Some(a) = crate::input::panel::panel_action(app, Frame::new(get_group::KEYCODE, code, 0x0a), &mut self.shift) {
            if matches!(a, Action::Single) {
                self.single = true;
            }
            if matches!(a, Action::RunHold) && app.meter.is_holding() {
                self.single = false;
            }
            app.run(a);
        }
    }
}

/// The PC's meter: the app with its settings in a file of the working folder (or `OPEN_DM_STATE_PATH`), its screen,
/// the servers, the simulated input.
struct Pc {
    app: App,
    view: crate::ui::SlintView,
    web: Option<crate::web::WebServer>,
    scpi: Option<crate::remote::Scpi>,
    sim: SimInput,
    panel: Panel,
    state_at: Instant,
    last_fn: opendm858_dmm::Function,
}

impl Pc {
    fn new(hw: HwOpts, net: NetOpts, input: Option<&str>, function: Option<&str>) -> Self {
        let state = App::state_path_from_env().unwrap_or_else(|| std::path::PathBuf::from("opendm858-state.txt"));
        let mut app = make_app(hw, Some(state), Clock::System);
        let view = make_view(&mut app, false);
        if let Some(a) = function.and_then(crate::script::function_action) {
            app.run(a);
        }
        // on a PC the page may use the meter: it is the developer's own machine
        app.remote_on = true;
        let base = input.and_then(|v| v.parse().ok()).unwrap_or_else(|| app.front.input().unwrap_or(0.1));
        let (web, scpi) = net.start();
        let last_fn = app.meter.settings().function;
        Self { app, view, web, scpi, sim: SimInput::new(base), panel: Panel::default(), state_at: Instant::now(), last_fn }
    }

    /// One turn: the simulated input, a measurement, the servers' requests. True when the page or a client did
    /// something (draw at once).
    fn turn(&mut self) -> bool {
        if self.app.front.is_sim() {
            let v = self.sim.value();
            self.app.set_input(v);
        }
        self.app.measure();
        self.app.poll_net();
        let mut user = false;
        if let Some(w) = self.web.as_mut() {
            user |= w.poll(&mut self.app, &mut self.view, &mut self.panel.shift, &mut self.panel.single);
        }
        if let Some(s) = self.scpi.as_mut() {
            s.poll(&mut self.app);
        }
        let f = self.app.meter.settings().function;
        if f != self.last_fn {
            self.panel = Panel::default();
            self.last_fn = f;
        }
        user
    }

    /// Draws what changed and hands it to the page.
    fn draw(&mut self) {
        let (_, frame) = self.view.frame(&self.app);
        self.app.take_shot(frame, W as usize, H as usize);
        if let Some(w) = self.web.as_mut() {
            w.publish(frame, W as usize, H as usize);
            if self.state_at.elapsed() >= Duration::from_millis(100) {
                self.state_at = Instant::now();
                w.publish_state(&self.app, self.panel.shift, self.panel.single);
            }
        }
    }
}

/// `--serve`: the meter headless, in the browser and over SCPI, until killed.
pub fn serve(hw: HwOpts, net: NetOpts, input: Option<&str>, function: Option<&str>) {
    print!("{HELP}");
    let mut pc = Pc::new(hw, net, input, function);
    loop {
        pc.turn();
        pc.draw();
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(feature = "desktop")]
pub use window::run as window;

#[cfg(not(feature = "desktop"))]
pub fn window(_hw: HwOpts, _net: NetOpts, _input: Option<&str>, _function: Option<&str>) {
    eprintln!("opendm858: --window needs the preview build: cargo run --features desktop -- --window (run.bat)");
    std::process::exit(2);
}

#[cfg(feature = "desktop")]
mod window {
    use super::*;
    use crate::input::touch::Touch;
    use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Window, WindowOptions};
    use opendm858_hal::dm858::panel::{key, led};
    use opendm858_render::Rect;

    const PANEL_H: i32 = 190;
    const WIN_W: i32 = W;
    const WIN_H: i32 = H + PANEL_H;

    /// A key of the drawn front panel.
    struct PanelKey {
        rect: Rect,
        label: &'static str,
        shift: &'static str,
        what: What,
    }

    #[derive(Clone, Copy, PartialEq)]
    enum What {
        Code(u8),
        Sim(SimCtl),
    }

    /// The LEDs of a key: the one of its own function and the one of its SHIFT function.
    fn key_leds(code: u8) -> &'static [u8] {
        match code {
            key::DCV => &[led::DCV],
            key::ACV => &[led::ACV],
            key::DCI => &[led::DCI],
            key::ACI => &[led::ACI],
            key::TWO_WIRE => &[led::TWO_WIRE, led::FOUR_WIRE],
            key::CONT => &[led::CONT, led::DIODE],
            key::CAP => &[led::CAP, led::SENSOR],
            key::FREQ => &[led::FREQ, led::PERIOD],
            key::SECOND => &[led::SECOND],
            key::SHIFT => &[led::SHIFT],
            key::RUN_HOLD => &[led::RUN_HOLD],
            key::SINGLE => &[led::SINGLE],
            _ => &[],
        }
    }

    fn layout() -> Vec<PanelKey> {
        let mut out = Vec::new();
        let y0 = H + 8;
        let h = 48;
        let mut row = |y: i32, x0: i32, w: i32, gap: i32, keys: &[(&'static str, &'static str, What)]| {
            let mut x = x0;
            for &(label, shift, what) in keys {
                out.push(PanelKey { rect: Rect::new(x, y, w, h), label, shift, what });
                x += w + gap;
            }
        };
        use What::{Code, Sim};
        row(y0, 8, 76, 4, &[
            ("DCV", "", Code(key::DCV)),
            ("ACV", "", Code(key::ACV)),
            ("DCI", "", Code(key::DCI)),
            ("ACI", "", Code(key::ACI)),
            ("2WR", "4WR", Code(key::TWO_WIRE)),
            ("CONT", "DIODE", Code(key::CONT)),
            ("CAP", "SENSOR", Code(key::CAP)),
            ("FREQ", "PERIOD", Code(key::FREQ)),
            ("2ND", "PRESET", Code(key::SECOND)),
            ("SHIFT", "", Code(key::SHIFT)),
        ]);
        row(y0, 8 + 10 * 80 + 12, 100, 4, &[("RUN/HOLD", "", Code(key::RUN_HOLD)), ("SINGLE", "", Code(key::SINGLE))]);
        row(y0 + 58, 8, 76, 4, &[
            ("TRIG", "", Code(key::TRIG)),
            ("UTIL", "", Code(key::UTILITY)),
            ("MATH", "", Code(key::MATH)),
            ("SAVE", "", Code(key::SAVE)),
            ("MEAS", "", Code(key::MEAS)),
            ("HELP", "", Code(key::HELP)),
            ("AUTO", "", Code(key::AUTO)),
            ("BACK", "", Code(key::BACK)),
            ("POWER", "", Code(key::POWER)),
        ]);
        row(y0 + 58, 8 + 9 * 80 + 12, 52, 4, &[
            ("<", "", Code(key::LEFT)),
            ("UP", "", Code(key::UP)),
            ("DN", "", Code(key::DOWN)),
            (">", "", Code(key::RIGHT)),
            ("OK", "", Code(key::OK)),
        ]);
        row(y0 + 116, 230, 76, 4, &[
            ("/10", "", Sim(SimCtl::Div10)),
            ("-1%", "", Sim(SimCtl::Down)),
            ("+1%", "", Sim(SimCtl::Up)),
            ("X10", "", Sim(SimCtl::Mul10)),
            ("+/-", "", Sim(SimCtl::Negate)),
            ("DRIFT", "", Sim(SimCtl::Drift)),
            ("NOISE", "", Sim(SimCtl::Noise)),
            ("OPEN", "", Sim(SimCtl::Open)),
            ("TOUCH", "", Sim(SimCtl::Touch)),
        ]);
        out
    }

    const fn rgb(r: u8, g: u8, b: u8) -> u32 {
        ((r as u32) << 16) | ((g as u32) << 8) | b as u32
    }

    fn fill(px: &mut [u32], r: Rect, c: u32) {
        for y in r.y.max(0)..(r.y + r.h).min(WIN_H) {
            for x in r.x.max(0)..(r.x + r.w).min(WIN_W) {
                px[(y * WIN_W + x) as usize] = c;
            }
        }
    }

    fn draw_panel(app: &App, px: &mut [u32], keys: &[PanelKey], leds: u32, sim: &SimInput, pressed: Option<usize>) {
        fill(px, Rect::new(0, H, WIN_W, PANEL_H), rgb(28, 30, 34));
        fill(px, Rect::new(0, H, WIN_W, 1), rgb(70, 74, 82));
        for (i, k) in keys.iter().enumerate() {
            let r = k.rect;
            let on = match k.what {
                What::Sim(SimCtl::Drift) => sim.drift,
                What::Sim(SimCtl::Noise) => sim.noise,
                What::Sim(SimCtl::Open) => sim.open,
                What::Sim(SimCtl::Touch) => sim.touch,
                _ => false,
            };
            let c = if pressed == Some(i) {
                rgb(90, 96, 110)
            } else if on {
                rgb(30, 110, 200)
            } else {
                rgb(52, 56, 64)
            };
            fill(px, r, rgb(16, 17, 20));
            fill(px, Rect::new(r.x + 2, r.y + 2, r.w - 4, r.h - 4), c);
            let white = rgb(230, 232, 236);
            if k.shift.is_empty() {
                font::text_centered(px, WIN_W, r.x + r.w / 2, r.y + r.h / 2 - 7, 2, k.label, white);
            } else {
                font::text_centered(px, WIN_W, r.x + r.w / 2, r.y + 8, 2, k.label, white);
                font::text_centered(px, WIN_W, r.x + r.w / 2, r.y + r.h - 14, 1, k.shift, rgb(80, 170, 255));
            }
            if let What::Code(code) = k.what {
                if !key_leds(code).is_empty() {
                    let lit = key_leds(code).iter().any(|&id| leds & (1 << id) != 0);
                    fill(px, Rect::new(r.x + r.w - 11, r.y + 5, 6, 6), if lit { rgb(80, 230, 120) } else { rgb(40, 44, 50) });
                }
            }
        }
        let label = rgb(150, 156, 168);
        let y = H + 8 + 116;
        font::text(px, WIN_W, 10, y + 6, 2, "SIM", label);
        let v = if app.front.is_sim() { format!("{:.5E}", sim.base) } else { "HARDWARE".into() };
        font::text(px, WIN_W, 10, y + 28, 1, &v, rgb(230, 232, 236));
    }

    /// Runs the preview until the window closes.
    pub fn run(hw: HwOpts, net: NetOpts, input: Option<&str>, function: Option<&str>) {
        print!("{HELP}");
        let mut pc = Pc::new(hw, net, input, function);
        let mut window = match Window::new("OpenDM858 preview", WIN_W as usize, WIN_H as usize, WindowOptions::default()) {
            Ok(w) => w,
            Err(e) => {
                eprintln!("opendm858: cannot open a window: {e}");
                std::process::exit(2);
            }
        };
        window.set_target_fps(60);
        let keys = layout();
        let mut px = vec![0u32; (WIN_W * WIN_H) as usize];
        let mut mouse_was_down = false;
        let mut touching: Option<(i32, i32)> = None;
        let mut pressed: Option<usize> = None;
        let mut last_title = Instant::now();
        while window.is_open() {
            pc.turn();
            // the mouse: a finger on the screen, a key press on the panel
            let (mx, my) = window.get_mouse_pos(MouseMode::Clamp).unwrap_or((0.0, 0.0));
            let (mx, my) = (mx as i32, my as i32);
            let down = window.get_mouse_down(MouseButton::Left);
            if down && !mouse_was_down {
                if my < H {
                    let at = (mx.clamp(0, W - 1), my);
                    pc.view.touch(&mut pc.app, Touch::Down(at.0, at.1));
                    touching = Some(at);
                } else if let Some(i) = keys.iter().position(|k| k.rect.contains(mx, my)) {
                    pressed = Some(i);
                    match keys[i].what {
                        What::Code(code) => pc.panel.key(&mut pc.app, code),
                        What::Sim(c) => pc.sim.apply(c),
                    }
                }
            }
            if let Some(last) = touching {
                let at = (mx.clamp(0, W - 1), my.clamp(0, H - 1));
                if !down {
                    pc.view.touch(&mut pc.app, Touch::Up(at.0, at.1));
                    touching = None;
                } else if at != last {
                    pc.view.touch(&mut pc.app, Touch::Move(at.0, at.1));
                    touching = Some(at);
                }
            }
            if !down {
                pressed = None;
            }
            mouse_was_down = down;
            if let Some((_, wy)) = window.get_scroll_wheel() {
                if my < H && wy != 0.0 {
                    let scale = 1.15f32.powf(wy.signum() * wy.abs().min(3.0));
                    pc.view.zoom(&mut pc.app, mx, my, scale);
                }
            }
            // the PC keyboard
            let shift_held = window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift);
            for k in window.get_keys_pressed(KeyRepeat::Yes) {
                let code = match k {
                    Key::Up => Some(key::UP),
                    Key::Down => Some(key::DOWN),
                    Key::Left => Some(key::LEFT),
                    Key::Right => Some(key::RIGHT),
                    Key::Enter | Key::NumPadEnter => Some(key::OK),
                    Key::Escape | Key::Backspace => Some(key::BACK),
                    Key::Tab => Some(key::SHIFT),
                    Key::Space => Some(key::RUN_HOLD),
                    Key::F1 => Some(key::HELP),
                    Key::F2 => Some(key::SAVE),
                    Key::F3 => Some(key::MATH),
                    Key::F4 => Some(key::TRIG),
                    Key::F5 => Some(key::UTILITY),
                    Key::F6 => Some(key::MEAS),
                    Key::F7 => Some(key::SECOND),
                    Key::F8 => Some(key::AUTO),
                    _ => None,
                };
                if let Some(code) = code {
                    pc.panel.key(&mut pc.app, code);
                    continue;
                }
                match k {
                    Key::F12 => {
                        let name = format!("dm858-screen-{}.png", crate::web::file_stamp(std::time::SystemTime::now()));
                        let png = opendm858_render::png::png(W as u32, H as u32, &px[..(W * H) as usize]);
                        match std::fs::write(&name, png) {
                            Ok(()) => println!("screenshot {name}"),
                            Err(e) => eprintln!("opendm858: {name}: {e}"),
                        }
                    }
                    Key::PageUp => pc.sim.apply(SimCtl::Mul10),
                    Key::PageDown => pc.sim.apply(SimCtl::Div10),
                    Key::Equal | Key::NumPadPlus => pc.sim.apply(SimCtl::Up),
                    Key::Minus | Key::NumPadMinus => pc.sim.apply(if shift_held { SimCtl::Negate } else { SimCtl::Down }),
                    Key::W => pc.sim.apply(SimCtl::Drift),
                    Key::N => pc.sim.apply(SimCtl::Noise),
                    Key::O => pc.sim.apply(SimCtl::Open),
                    _ => {}
                }
            }
            // the probes: C held, or the TOUCH button held, is a short
            let touch_btn = down && pressed.is_some_and(|i| keys[i].what == What::Sim(SimCtl::Touch));
            pc.sim.touch = touch_btn || window.is_key_down(Key::C);

            pc.draw();
            let frame = pc.view.frame_words();
            px[..(W * H) as usize].copy_from_slice(frame);
            let leds = crate::input::panel::led_mask(&pc.app, pc.panel.shift, pc.panel.single);
            draw_panel(&pc.app, &mut px, &keys, leds, &pc.sim, pressed);
            if let Err(e) = window.update_with_buffer(&px, WIN_W as usize, WIN_H as usize) {
                eprintln!("opendm858: window: {e}");
                break;
            }
            if last_title.elapsed() > Duration::from_millis(500) {
                window.set_title(&format!("OpenDM858 preview - {}", pc.app.status()));
                last_title = Instant::now();
            }
        }
    }
}

/// A 5x7 bitmap font for the preview's panel labels (upper case, digits, a few signs).
#[cfg(any(feature = "desktop", test))]
mod font {
    const GLYPHS: &[(char, [u8; 7])] = &[
        ('A', [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        ('B', [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E]),
        ('C', [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E]),
        ('D', [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E]),
        ('E', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F]),
        ('F', [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10]),
        ('G', [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F]),
        ('H', [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11]),
        ('I', [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        ('J', [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C]),
        ('K', [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11]),
        ('L', [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F]),
        ('M', [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11]),
        ('N', [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11]),
        ('O', [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        ('P', [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10]),
        ('Q', [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D]),
        ('R', [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11]),
        ('S', [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E]),
        ('T', [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04]),
        ('U', [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E]),
        ('V', [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04]),
        ('W', [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A]),
        ('X', [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11]),
        ('Y', [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04]),
        ('Z', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F]),
        ('0', [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E]),
        ('1', [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E]),
        ('2', [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F]),
        ('3', [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E]),
        ('4', [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02]),
        ('5', [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E]),
        ('6', [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E]),
        ('7', [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08]),
        ('8', [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E]),
        ('9', [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C]),
        ('/', [0x01, 0x01, 0x02, 0x04, 0x08, 0x10, 0x10]),
        ('+', [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00]),
        ('-', [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00]),
        ('%', [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03]),
        ('<', [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02]),
        ('>', [0x08, 0x04, 0x02, 0x01, 0x02, 0x04, 0x08]),
        ('.', [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C]),
        (':', [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00]),
        ('=', [0x00, 0x00, 0x1F, 0x00, 0x1F, 0x00, 0x00]),
    ];

    fn glyph(c: char) -> Option<&'static [u8; 7]> {
        let c = c.to_ascii_uppercase();
        GLYPHS.iter().find(|(g, _)| *g == c).map(|(_, b)| b)
    }

    /// The width of `s` at `scale` (6 columns a character with its gap, the last gap left out).
    pub fn width(s: &str, scale: i32) -> i32 {
        (s.chars().count() as i32 * 6 - 1).max(0) * scale
    }

    /// `s` with its top-left corner at (x, y), `scale` pixels a dot, into a frame `w` pixels wide.
    pub fn text(px: &mut [u32], w: i32, x: i32, y: i32, scale: i32, s: &str, c: u32) {
        let h = px.len() as i32 / w;
        for (i, ch) in s.chars().enumerate() {
            let Some(rows) = glyph(ch) else { continue };
            let gx = x + i as i32 * 6 * scale;
            for (ry, bits) in rows.iter().enumerate() {
                for rx in 0..5 {
                    if bits & (0x10 >> rx) == 0 {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let (px_x, px_y) = (gx + rx * scale + dx, y + ry as i32 * scale + dy);
                            if (0..w).contains(&px_x) && (0..h).contains(&px_y) {
                                px[(px_y * w + px_x) as usize] = c;
                            }
                        }
                    }
                }
            }
        }
    }

    /// `s` centred on `cx`, its top at `y`.
    pub fn text_centered(px: &mut [u32], w: i32, cx: i32, y: i32, scale: i32, s: &str, c: u32) {
        text(px, w, cx - width(s, scale) / 2, y, scale, s, c);
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn every_label_of_the_panel_has_its_glyphs() {
            for s in ["DCV", "RUN/HOLD", "SENSOR", "PERIOD", "PRESET", "/10", "-1%", "+1%", "X10", "+/-", "UTIL", "<", ">", "1.23E+00"] {
                for c in s.chars() {
                    assert!(super::glyph(c).is_some(), "{c:?} of {s:?}");
                }
            }
            let mut px = vec![0u32; 100 * 20];
            super::text(&mut px, 100, 0, 0, 2, "A", 1);
            assert_eq!(px.iter().filter(|&&p| p == 1).count(), 4 * 18, "the A is 18 dots of 2x2");
        }
    }
}
