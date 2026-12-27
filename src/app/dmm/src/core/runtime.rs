// Copyright (C) 2026 OpenDM858
// SPDX-License-Identifier: GPL-2.0-or-later

//! The core on its own thread: one acquisition thread owns the front end and the instrument; the screen, the SCPI
//! servers and the web page talk to it through a [`CoreHandle`] - commands in, snapshots and the memory out - so
//! nothing they do (a slow frame, a busy socket) can make it miss a conversion. The thread sleeps until the next
//! conversion is due or a command comes; `on_start` runs on it first (the meter raises it to real-time priority there),
//! and `on_turn` at each of its turns, ten a second or more whatever the front end does (the meter tells its guard).

use std::sync::mpsc::{self, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use opendm858_hal::dm858::frontend::{Converter, Debug, DebugReply, FrontEndError};

use super::acquire::{Setup, Step};
use super::bar::{Bar, BarSlot};
use super::beeper::Sound;
use super::instrument::{Command, CommandError, Instrument, Snapshot, Stepper};
use super::memory::{Memory, CAPACITY};
use super::reading::Reading;

/// The longest the thread sleeps without looking at the front end.
const MAX_SLEEP: Duration = Duration::from_millis(20);
/// How long it waits after the front end failed before it tries again.
const RETRY: Duration = Duration::from_millis(100);

enum Msg {
    Cmd(Command, Option<Sender<Result<(), CommandError>>>),
    Debug(Debug, Sender<Result<DebugReply, FrontEndError>>),
}

struct Shared {
    snap: Mutex<Snapshot>,
    bar: Arc<BarSlot>,
    cv: Condvar,
    memory: Arc<Memory>,
    /// the core's clock: its readings' times are nanoseconds since this
    clock: Instant,
}

/// A handle on the running core; clone it for each user. The core stops when the last handle is gone.
#[derive(Clone)]
pub struct CoreHandle {
    tx: Sender<Msg>,
    shared: Arc<Shared>,
}

impl CoreHandle {
    /// Sends a command without waiting for it.
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.send(Msg::Cmd(cmd, None));
    }

    /// Sends a command and waits until the core took it.
    pub fn call(&self, cmd: Command) -> Result<(), CommandError> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Msg::Cmd(cmd, Some(tx))).map_err(|_| CommandError::FrontEnd(FrontEndError::Bus))?;
        rx.recv().unwrap_or(Err(CommandError::FrontEnd(FrontEndError::Bus)))
    }

    /// The instrument as it stood after its last reading or command.
    pub fn snapshot(&self) -> Snapshot {
        *self.shared.snap.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The first reading after reading `after` (any, for `None`), waiting up to `timeout` for it.
    pub fn wait(&self, after: Option<u64>, timeout: Duration) -> Option<Reading> {
        let newer = |s: &Snapshot| s.last.filter(|r| after.is_none_or(|a| r.seq > a));
        let guard = self.shared.snap.lock().unwrap_or_else(|e| e.into_inner());
        let (guard, _) = self
            .shared
            .cv
            .wait_timeout_while(guard, timeout, |s| newer(s).is_none())
            .unwrap_or_else(|e| e.into_inner());
        newer(&guard)
    }

    /// The reading memory.
    pub fn memory(&self) -> Arc<Memory> {
        Arc::clone(&self.shared.memory)
    }

    /// The bargraph's conversion since the last take (`bar.rs`).
    pub fn take_bar(&self) -> Option<Bar> {
        self.shared.bar.take()
    }

    /// Raw access to the front end, for hardware experiments; waits for the answer.
    pub fn debug(&self, req: Debug) -> Result<DebugReply, FrontEndError> {
        let (tx, rx) = mpsc::channel();
        self.tx.send(Msg::Debug(req, tx)).map_err(|_| FrontEndError::Bus)?;
        rx.recv().unwrap_or(Err(FrontEndError::Bus))
    }

    /// The core's clock now, on the time scale of its readings.
    pub fn now_ns(&self) -> u64 {
        self.shared.clock.elapsed().as_nanos() as u64
    }
}

/// The core as its users see it, whether it runs on a thread of its own ([`CoreHandle`]) or on a clock that moves
/// only when someone waits ([`SteppedCore`], for tests and scripts).
pub trait Core: Send + Sync {
    /// Sends a command and waits until the core took it.
    fn call(&self, cmd: Command) -> Result<(), CommandError>;
    /// The instrument as it stands.
    fn snapshot(&self) -> Snapshot;
    /// The first reading after reading `after` (any, for `None`), waiting up to `timeout` for it.
    fn wait(&self, after: Option<u64>, timeout: Duration) -> Option<Reading>;
    /// The reading memory.
    fn memory(&self) -> Arc<Memory>;
    /// The bargraph's conversion since the last take.
    fn take_bar(&self) -> Option<Bar>;
    /// Raw access to the front end, for hardware experiments.
    fn debug(&self, req: Debug) -> Result<DebugReply, FrontEndError>;
    /// The core's clock now, on the time scale of its readings.
    fn now_ns(&self) -> u64;
}

impl Core for CoreHandle {
    fn call(&self, cmd: Command) -> Result<(), CommandError> {
        CoreHandle::call(self, cmd)
    }

    fn snapshot(&self) -> Snapshot {
        CoreHandle::snapshot(self)
    }

    fn wait(&self, after: Option<u64>, timeout: Duration) -> Option<Reading> {
        CoreHandle::wait(self, after, timeout)
    }

    fn memory(&self) -> Arc<Memory> {
        CoreHandle::memory(self)
    }

    fn take_bar(&self) -> Option<Bar> {
        CoreHandle::take_bar(self)
    }

    fn debug(&self, req: Debug) -> Result<DebugReply, FrontEndError> {
        CoreHandle::debug(self, req)
    }

    fn now_ns(&self) -> u64 {
        CoreHandle::now_ns(self)
    }
}

/// A core on a virtual clock: time moves on only while someone waits for a reading, so a run is the same every time.
pub struct SteppedCore<C> {
    stepper: Mutex<Stepper<C>>,
}

impl<C: Converter> SteppedCore<C> {
    pub fn new(stepper: Stepper<C>) -> Self {
        Self { stepper: Mutex::new(stepper) }
    }

    /// Runs the clock on by `dt` without waiting for anything.
    pub fn advance(&self, dt: Duration) {
        let _ = self.lock().advance(dt.as_nanos() as u64);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Stepper<C>> {
        self.stepper.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<C: Converter + Send> Core for SteppedCore<C> {
    fn call(&self, cmd: Command) -> Result<(), CommandError> {
        self.lock().apply(cmd)
    }

    fn snapshot(&self) -> Snapshot {
        self.lock().snapshot()
    }

    fn wait(&self, after: Option<u64>, timeout: Duration) -> Option<Reading> {
        const STEP: u64 = 5_000_000;
        let mut s = self.lock();
        let newer = |s: &Stepper<C>| s.snapshot().last.filter(|r| after.is_none_or(|a| r.seq > a));
        let mut waited = 0;
        loop {
            if let Some(r) = newer(&s) {
                return Some(r);
            }
            if waited >= timeout.as_nanos() as u64 || s.advance(STEP).is_err() {
                return None;
            }
            waited += STEP;
        }
    }

    fn memory(&self) -> Arc<Memory> {
        Arc::clone(self.lock().instrument().memory())
    }

    fn take_bar(&self) -> Option<Bar> {
        self.lock().instrument().bar().take()
    }

    fn debug(&self, req: Debug) -> Result<DebugReply, FrontEndError> {
        self.lock().instrument_mut().debug(req)
    }

    fn now_ns(&self) -> u64 {
        self.lock().now()
    }
}

/// Starts the core on `fe` with `setup`, running, on a thread of its own; `on_start` runs on that thread first and
/// `on_turn` at each of its turns, and the beeper tells `sound` from it.
pub fn spawn<C, F, T>(
    fe: C,
    setup: Setup,
    on_start: F,
    mut on_turn: T,
    sound: Option<Sound>,
) -> Result<CoreHandle, FrontEndError>
where
    C: Converter + Send + 'static,
    F: FnOnce() + Send + 'static,
    T: FnMut() + Send + 'static,
{
    let memory = Arc::new(Memory::new(CAPACITY));
    let clock = Instant::now();
    let now = move || clock.elapsed().as_nanos() as u64;
    let mut inst = Instrument::new(fe, setup, Arc::clone(&memory), now())?;
    inst.set_sound(sound);
    inst.apply(Command::Run, now()).map_err(|_| FrontEndError::Invalid)?;
    let bar = Arc::clone(inst.bar());
    let shared = Arc::new(Shared { snap: Mutex::new(inst.snapshot()), bar, cv: Condvar::new(), memory, clock });
    let (tx, rx) = mpsc::channel::<Msg>();
    let core = Arc::clone(&shared);
    thread::Builder::new()
        .name("core".into())
        .spawn(move || {
            let publish = |inst: &Instrument<C>| {
                *core.snap.lock().unwrap_or_else(|e| e.into_inner()) = inst.snapshot();
                core.cv.notify_all();
            };
            // the snapshot is published before the reply: a caller sees what its command did (SCPI's READ? arms
            // the model and looks at once - the snapshot from before had it idle with nothing taken)
            let handle = |inst: &mut Instrument<C>, msg: Msg| match msg {
                Msg::Cmd(cmd, reply) => {
                    let r = inst.apply(cmd, now());
                    publish(inst);
                    if let Some(tx) = reply {
                        let _ = tx.send(r);
                    }
                }
                Msg::Debug(req, tx) => {
                    let r = inst.debug(req);
                    publish(inst);
                    let _ = tx.send(r);
                }
            };
            on_start();
            loop {
                on_turn();
                loop {
                    match rx.try_recv() {
                        Ok(msg) => handle(&mut inst, msg),
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return,
                    }
                }
                let wait = match inst.step(now()) {
                    Ok(Step::Reading(_)) => {
                        publish(&inst);
                        continue;
                    }
                    Ok(Step::Busy) => continue,
                    Ok(Step::Wait { due_ns }) => Duration::from_nanos(due_ns.saturating_sub(now())).min(MAX_SLEEP),
                    Err(_) => {
                        publish(&inst);
                        RETRY
                    }
                };
                match rx.recv_timeout(wait) {
                    Ok(msg) => handle(&mut inst, msg),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        })
        .map_err(|_| FrontEndError::Bus)?;
    Ok(CoreHandle { tx, shared })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    use opendm858_hal::dm858::frontend::{Config, Configured, Poll};
    use opendm858_hal::dm858::sim::{Profile, SimConverter};

    use super::*;
    use crate::settings::{Function, Range, Rate};

    /// The simulator, telling how many conversions it lost.
    struct Shared858 {
        sim: SimConverter,
        lost: Arc<AtomicU64>,
    }

    impl Converter for Shared858 {
        fn configure(&mut self, cfg: Config, now_ns: u64) -> Result<Configured, FrontEndError> {
            self.sim.configure(cfg, now_ns)
        }

        fn poll(&mut self, now_ns: u64) -> Result<Poll, FrontEndError> {
            let p = self.sim.poll(now_ns);
            self.lost.store(self.sim.lost(), Ordering::Relaxed);
            p
        }
    }

    #[test]
    fn a_command_returns_once_the_snapshot_shows_it() {
        // SCPI's READ? arms the model and looks at the snapshot straight after: it must not see the one before
        let core = spawn(SimConverter::new(Profile::Ideal, 1), Setup::default(), || {}, || {}, None).unwrap();
        for i in 0..600 {
            let rate = [Rate::Fast, Rate::Medium, Rate::Slow][i % 3];
            core.call(Command::Rate(rate)).unwrap();
            assert_eq!(core.snapshot().setup.rate, rate, "call {i}");
        }
    }

    #[test]
    fn the_beeper_tells_the_buzzer_from_the_cores_thread() {
        let mut sim = SimConverter::new(Profile::Dm858, 9);
        sim.set_input(Function::Cont.wire(), 2.0, 0);
        let (tx, rx) = mpsc::channel();
        let sound: Sound = Box::new(move |on| {
            let _ = tx.send((on, thread::current().name().map(String::from)));
        });
        let setup = Setup { function: Function::Cont, ..Setup::default() };
        let core = spawn(sim, setup, || {}, || {}, Some(sound)).unwrap();
        let (on, name) = rx.recv_timeout(Duration::from_secs(2)).expect("a beep on a closed contact");
        assert!(on);
        assert_eq!(name.as_deref(), Some("core"));
        core.send(Command::Function(Function::Dcv));
        let (on, _) = rx.recv_timeout(Duration::from_secs(2)).expect("quiet on DCV");
        assert!(!on);
    }

    #[test]
    fn a_threaded_core_runs_and_counts_what_it_misses() {
        let lost = Arc::new(AtomicU64::new(0));
        let mut sim = SimConverter::new(Profile::Dm858, 1);
        let now = 0;
        sim.set_input(Function::Dcv.wire(), 1.25, now);
        let started = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&started);
        let setup = Setup { range: Range::Index(2), rate: Rate::Fast, ..Setup::default() };
        let hook = move || flag.store(true, Ordering::Relaxed);
        let core = spawn(Shared858 { sim, lost: Arc::clone(&lost) }, setup, hook, || {}, None).unwrap();
        let first = core.wait(None, Duration::from_secs(2)).expect("a reading within 2 s");
        let next = core.wait(Some(first.seq), Duration::from_secs(2)).expect("and another");
        assert!(next.seq > first.seq);
        thread::sleep(Duration::from_millis(1000));
        let snap = core.snapshot();
        assert!(started.load(Ordering::Relaxed), "the hook ran on the core's thread");
        assert!(snap.counters.readings >= 20, "{:?}", snap.counters);
        // every conversion missed is counted. The converter's count runs ahead of the snapshot by up to one of the
        // core's turns (a conversion missed between the two reads), so they must agree at some moment, not at any:
        // a core that undercounts never does
        let agree = (0..200).any(|_| {
            let same = core.snapshot().counters.lost == lost.load(Ordering::Relaxed);
            if !same {
                thread::sleep(Duration::from_millis(5));
            }
            same
        });
        assert!(
            agree,
            "every conversion missed is counted: {:?}, the converter {}",
            core.snapshot().counters,
            lost.load(Ordering::Relaxed)
        );
        assert!((snap.last.unwrap().value - 1.25).abs() < 1e-3);
        // commands go through; the memory is shared
        core.call(Command::Rate(Rate::Medium)).unwrap();
        assert_eq!(core.snapshot().setup.rate, Rate::Medium);
        assert_eq!(core.call(Command::Rel(true)), Ok(()));
        assert!(core.memory().span().total >= snap.counters.readings);
    }
}
