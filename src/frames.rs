//! The race at a fixed logic rate, pictures in between (recomp_kit GUIDE 8b).
//!
//! The race's loop (in 0x49d5e4) runs the logic (cars, AI, collisions) with the time step
//! [0x6569d8], then takes the next step (0x4b0554, called at 0x49d960), takes the render lock and
//! draws: the buffer swap of the last picture (0x49cda0), the clear (0x49cd64), the scene
//! (0x49d4a0). The physics is fixed point and made for steps of at least 700/65 ms (the game's
//! own smallest): with steps of 1 or 2 ms (unlimited pictures) the computer's cars stopped
//! after the start and every touch did great damage (collision speeds are distances divided by
//! the step, 0x420c0c). So the logic runs at a fixed rate with steps of exactly that length,
//! and while the next frame is not due the drawing runs again as a picture of its own, with
//! the game's static data put back after it. Every picture shows the race a frame late,
//! between the last two logic frames (`pictures`).
//!
//! The pictures run while the memory already holds the next frame's logic (the loop takes the
//! time step after the logic): they put the cars and the camera where they were between the
//! last two drawn frames, whatever the logic has made of them since.

use recomp::rt::{Cpu, ESP, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};
use win32::platform::tween::{self, LogicClock, Pacer, Statics, call_regs};
use win32::platform::{frame_limit, guest_call, hold_turn, mem};

/// The race loop's call of the time step returns here.
const RACE_STEP_RETURN: Us = Us(0x49d965);

/// The race's drawing, as the loop does it after the time step (0x49da45..0x49d9a2): the HUD
/// over the last picture (inline in the loop, `hud` does the same), the buffer swap, the clear
/// and the scene. No arguments.
const SWAP: Us = Us(0x49cda0);
const HUD_OFF: Us = Us(0x585120);
const CLEAR: Us = Us(0x49cd64);
pub const SCENE: Us = Us(0x49d4a0);

/// The views on the screen: a local of the race's function (`[esp + 0xc]`, a byte).
const VIEWS_LOCAL: u32 = 0xc;
static VIEWS: AtomicU32 = AtomicU32::new(1);

/// The game's static data (DGROUP and .bss), put back after each picture.
static STATICS: [Statics; 2] = [
    Statics {
        range: (0x4e5000, 0x4f3600),
        left: &[],
    },
    Statics {
        range: (0x4f4000, 0x72e200),
        left: &[],
    },
];

/// The most logic frames a second: steps of 722 or 723 / 65 ms, a little more than the game's
/// smallest (700). Fewer pictures a second than that (a limit or vsync below 90) make the
/// logic as slow as the pictures, a picture each frame: at 90 frames, 60 pictures showed the
/// race in steps of one and two frames.
const RATE_MAX: u32 = 90;
/// The fewest (the game's largest step is 461 ms).
const RATE_MIN: u32 = 20;
/// The game's time unit: 1/65 ms.
const UNITS_A_SECOND: u64 = 65_000;
/// The game's largest step (461 ms).
const STEP_MAX: u64 = 30_000;

pub static PACER: Pacer = Pacer::new();

/// The logic's clocks by rate (one for each rate used so far).
static CLOCKS: Mutex<Vec<(u32, &'static LogicClock)>> = Mutex::new(Vec::new());

/// The rate in `LAST` of a race locked to the display (`Lock`).
const LOCKED: u32 = 0;

/// With vsync the race locked to the display's refreshes: a picture every `refreshes`, a logic
/// frame every `pictures` pictures (the fewest that keep it at most `RATE_MAX` a second), the
/// swap pacing, the pictures between at exact steps (`k / pictures` of a frame). The logic by
/// our clock beside the display's, the pictures' places from when our clock said they would
/// be shown, had a light judder at 120 Hz (issue #8; also with vsync).
#[derive(Clone, Copy, PartialEq)]
struct Lock {
    /// a refresh of the display
    every: Duration,
    refreshes: u32,
    pictures: u32,
}

impl Lock {
    /// The race's lock now: vsync on and the display's refresh known.
    fn now() -> Option<Lock> {
        if !frame_limit::vsync() {
            return None;
        }
        let every = refresh()?;
        let min = frame_limit::min_period();
        let refreshes = (min.div_duration_f64(every) - 0.02).ceil().max(1.0) as u32;
        let rate = 1.0 / (every * refreshes).as_secs_f64();
        let pictures = (rate / RATE_MAX as f64 - 0.01).ceil().max(1.0) as u32;
        Some(Lock {
            every,
            refreshes,
            pictures,
        })
    }

    /// A logic frame's length.
    fn frame(&self) -> Duration {
        self.every * (self.refreshes * self.pictures)
    }

    /// The game's clock in its units at logic frame `n`.
    fn units(&self, n: u64) -> u64 {
        (n as f64 * self.frame().as_secs_f64() * UNITS_A_SECOND as f64).round() as u64
    }
}

/// A refresh of the window's display: its refresh rate (Windows says 59 for 59.94 Hz), the
/// compositor's more exact period when the two agree (the compositor's can be another
/// display's).
fn refresh() -> Option<Duration> {
    let hz = win32::platform::window::refresh_hz().filter(|&hz| hz >= 20.0);
    let vblank = win32::platform::window::vblank()
        .map(|(_, every)| every)
        .filter(|e| !e.is_zero());
    match (hz, vblank) {
        (Some(hz), Some(v)) if (v.as_secs_f64() * hz - 1.0).abs() < 0.02 => Some(v),
        (Some(hz), _) => Some(Duration::from_secs_f64(1.0 / hz)),
        (None, v) => v,
    }
}

/// The lock the race runs with (None: by our clock).
static LOCK: Mutex<Option<Lock>> = Mutex::new(None);
/// The picture between logic frames being drawn (1 to `pictures - 1`), locked.
static PICTURE_K: AtomicU32 = AtomicU32::new(0);

/// At each buffer swap: in a locked race the swap paces (each picture shown for `refreshes`,
/// the present thread waiting for each swap), our clock only in case the driver ignores
/// vsync; else `frame_limit::pace`.
pub fn pace() {
    let lock = *LOCK.lock().unwrap();
    let lock = lock.filter(|_| racing().is_some_and(|(_, _, r)| r == LOCKED));
    win32::platform::gl::set_swap_wait(lock.is_some());
    match lock {
        Some(l) => {
            win32::platform::gl::set_swap_interval(l.refreshes);
            PACER.pace((l.every * l.refreshes).div_f64(1.02));
        }
        None => frame_limit::pace(&PACER, Duration::from_millis(1)),
    }
}

/// The last race step: when, its logic frame's number and the rate.
static LAST: Mutex<Option<(Instant, u64, u32)>> = Mutex::new(None);
/// The newest logic frame's number.
static FRAME: AtomicU64 = AtomicU64::new(0);
/// A picture between logic frames is being drawn.
static PICTURE: AtomicBool = AtomicBool::new(false);

/// The game's clock in its units at logic frame `n` of `rate` a second.
fn units(n: u64, rate: u32) -> u64 {
    n * UNITS_A_SECOND / rate as u64
}

/// The time between two pictures as the pace keeps it (`frame_limit::pace`): the limit, with
/// vsync a whole number of the display's refreshes.
fn picture_period() -> Duration {
    let min = frame_limit::min_period();
    if !frame_limit::vsync() {
        return min;
    }
    let refresh = win32::platform::window::vblank()
        .map(|(_, every)| every)
        .or_else(|| {
            win32::platform::window::refresh_hz().map(|hz| Duration::from_secs_f64(1.0 / hz))
        });
    match refresh {
        Some(every) if !every.is_zero() => {
            every * (min.div_duration_f64(every) - 0.02).ceil().max(1.0) as u32
        }
        _ => min,
    }
}

/// The logic's rate for pictures `period` apart.
fn rate(period: Duration) -> u32 {
    if period.is_zero() {
        return RATE_MAX;
    }
    ((1.0 / period.as_secs_f64()).round() as u32).clamp(RATE_MIN, RATE_MAX)
}

/// The logic's clock at `rate` frames a second.
fn clock(rate: u32) -> &'static LogicClock {
    let mut c = CLOCKS.lock().unwrap();
    if let Some(&(_, l)) = c.iter().find(|(r, _)| *r == rate) {
        return l;
    }
    let l: &'static LogicClock = Box::leak(Box::new(LogicClock::new(rate)));
    c.push((rate, l));
    l
}

/// The race's last step, if it is less than 250 ms ago (a race runs, not paused).
fn racing() -> Option<(Instant, u64, u32)> {
    LAST.lock()
        .unwrap()
        .filter(|(t, _, _)| t.elapsed() < Duration::from_millis(250))
}

/// Whether the time step (0x4b0554) was called by the race loop (`c` at its entry).
pub fn is_race_step(c: &Cpu) -> bool {
    mem().rd32(c.r[ESP]) == RACE_STEP_RETURN.at()
}

/// A savestate was loaded: the race's clock starts anew and the pictures forget the places
/// they kept (the next step is the first of a race).
pub fn after_load() {
    *LAST.lock().unwrap() = None;
    crate::pictures::forget();
}

/// The race's views (2: split screen).
pub fn views() -> u32 {
    VIEWS.load(Ordering::Relaxed)
}

/// The race loop's time step: pictures until the next logic frame is due, then its step.
pub fn race_step(c: &mut Cpu) -> u32 {
    // (called after the time step returned: esp is the race function's)
    let views = mem().rd8(c.r[ESP] + VIEWS_LOCAL) as u32;
    VIEWS.store(views, Ordering::Relaxed);
    if let Some(lock) = Lock::now() {
        return locked_step(c, lock);
    }
    *LOCK.lock().unwrap() = None;
    let period = picture_period();
    let rate = rate(period);
    let logic = clock(rate);
    let last = racing();
    // a new race, back from a pause or another rate: the clock starts anew
    if last.is_none_or(|(_, _, r)| r != rate) {
        logic.reset();
        crate::pictures::forget();
    }
    let (n, _) = logic.frame(|| picture(c), &PACER, period);
    let prev = match last {
        Some((_, p, r)) if r == rate && n > p => p,
        // the first frame (n = 0) or a clock started anew: one frame
        _ => n.saturating_sub(1),
    };
    *LAST.lock().unwrap() = Some((Instant::now(), n, rate));
    FRAME.store(n, Ordering::Relaxed);
    let step = if n == 0 {
        units(1, rate)
    } else {
        units(n, rate) - units(prev, rate)
    };
    step.min(STEP_MAX) as u32
}

/// `race_step` locked to the display: the pictures between (each swap waits for its
/// refresh), then the step of one logic frame.
fn locked_step(c: &mut Cpu, lock: Lock) -> u32 {
    let last = racing();
    let same = std::mem::replace(&mut *LOCK.lock().unwrap(), Some(lock)) == Some(lock);
    if !same {
        let frame = lock.frame().as_secs_f64();
        eprintln!(
            "race: locked to the display, a picture every {} refreshes, {} a logic frame, \
             {:.1} logic frames a second",
            lock.refreshes,
            lock.pictures,
            1.0 / frame
        );
    }
    let n = match last {
        Some((_, n, LOCKED)) if same => {
            for k in 1..lock.pictures {
                PICTURE_K.store(k, Ordering::Relaxed);
                picture(c);
            }
            n + 1
        }
        // a new race, back from a pause or another pace: anew
        _ => {
            crate::pictures::forget();
            0
        }
    };
    *LAST.lock().unwrap() = Some((Instant::now(), n, LOCKED));
    FRAME.store(n, Ordering::Relaxed);
    let step = if n == 0 {
        lock.units(1)
    } else {
        lock.units(n) - lock.units(n - 1)
    };
    step.min(STEP_MAX) as u32
}

/// A picture between logic frames: the race's drawing again (the HUD over the last picture, its
/// swap, the clear, the scene), everything it changed in the game's static data put back (no
/// other guest thread runs meanwhile).
fn picture(c: &mut Cpu) {
    let regs = tween::save(c);
    let saved = STATICS.each_ref().map(Statics::save);
    PICTURE.store(true, Ordering::Relaxed);
    hold_turn(true);
    // (the loop draws the HUD only while [0x585120] is 0; 0x47f994 after the swap, a network
    // game's, is not for pictures)
    if mem().rd32(HUD_OFF.at()) == 0 {
        hud(c);
    }
    guest_call(c, SWAP.at(), &[]);
    guest_call(c, CLEAR.at(), &[]);
    guest_call(c, SCENE.at(), &[]);
    hold_turn(false);
    PICTURE.store(false, Ordering::Relaxed);
    for (s, v) in STATICS.iter().zip(saved) {
        s.restore(v);
    }
    tween::restore(c, &regs);
}

/// Where a picture drawn now is in the race, in 1/256 of a frame from the newest noted logic
/// frame's places (0) to its own (256), a frame late. A picture first shows the one before
/// (the HUD, the swap) and is shown itself a swap later: it can be after the next frame is due
/// (above 256, up to 512): the loop has worked out that frame's logic already (it takes the
/// time step after the logic), so it shows the places between the newest noted and the
/// memory's.
fn alpha(logic: &LogicClock) -> Option<u32> {
    let (due, _) = logic.newest()?;
    let shown = PACER.next_shown();
    let d = shown.saturating_duration_since(due).as_nanos() * 256 / logic.frame_time().as_nanos();
    Some(d.min(512) as u32)
}

/// The race's scene, the logic frame's own drawing and each picture's: the race shown a frame
/// late. The logic frame's own drawing notes where everything is first.
pub fn scene(c: &mut Cpu) {
    let Some((_, _, rate)) = racing() else {
        return call_original(c, SCENE.at());
    };
    if !PICTURE.load(Ordering::Relaxed) {
        crate::pictures::noted(FRAME.load(Ordering::Relaxed));
    }
    let alpha = if rate == LOCKED {
        // the logic frame's own: the newest noted (the memory's); the k-th picture after it:
        // k / pictures towards the logic's next
        let pictures = LOCK.lock().unwrap().map_or(1, |l| l.pictures);
        let k = if PICTURE.load(Ordering::Relaxed) {
            PICTURE_K.load(Ordering::Relaxed)
        } else {
            0
        };
        Some(256 + 256 * k / pictures)
    } else {
        alpha(clock(rate))
    };
    crate::pictures::draw(alpha, || call_original(c, SCENE.at()));
}

/// The HUD over the picture before its swap, as the race's loop draws it (0x49dabf..0x49dbac:
/// per view, Glide's state set around it).
fn hud(c: &mut Cpu) {
    let m = mem();
    let views = VIEWS.load(Ordering::Relaxed);
    let view = |k: u32| Us(0x6699c0).at() + k * 0xd4;
    let select = |c: &mut Cpu, k: u32| {
        // more than one display: the view's own
        if m.rd8(Us(0x699e52).at()) != 0 {
            let f = m.rd32(Us(0x699e64).at());
            call_regs(c, f, [k, 0, 0, 0]);
        }
    };
    let glide = |c: &mut Cpu, thunk: u32, args: &[u32]| {
        guest_call(c, Us(thunk).at(), args);
    };
    let cleared = || m.wr32(Us(0x5ace1c).at(), u32::MAX);
    if m.rd32(Us(0x5a9d94).at()) != 0
        && (m.rd8(Us(0x668184).at()) & 3 == 0 || m.rd8(Us(0x699e52).at()) != 0)
    {
        for k in 0..views {
            select(c, k);
            glide(c, 0x4e22dc, &[7]);
            glide(c, 0x4e2246, &[4]);
            glide(c, 0x4e2228, &[0]);
            glide(c, 0x4e225e, &[1]);
            let (v, d) = (view(k), k * 0xd4);
            let r = call_regs(c, Us(0x49f00c).at(), [v, d, v, k]);
            call_regs(c, Us(0x49e1cc).at(), [r, d, v, k]);
            call_regs(c, Us(0x477b80).at(), [m.rd32(v), d, v, k]);
            glide(c, 0x4e225e, &[0]);
            glide(c, 0x4e22dc, &[1]);
            call_regs(c, Us(0x4a07b0).at(), [0xffff_aaaa, d, view(k + 1), k]);
            cleared();
        }
    }
    if m.rd8(Us(0x58fcbd).at()) != 0 {
        guest_call(c, Us(0x4a6dc0).at(), &[]);
    }
    for k in 0..views {
        select(c, k);
        glide(c, 0x4e22dc, &[7]);
        glide(c, 0x4e2246, &[4]);
        glide(c, 0x4e2228, &[0]);
        glide(c, 0x4e225e, &[1]);
        let (v, e) = (view(k), if k == 0 { 0 } else { u32::MAX });
        call_regs(c, Us(0x49f00c).at(), [v, 0, 4 * k, e]);
        let player = Us(0x6656a0).at() + m.rd8(Us(0x668160).at()) as u32 * 0x558;
        call_regs(c, Us(0x49cdd8).at(), [player, Us(0x656764).at(), 4 * k, e]);
        glide(c, 0x4e2240, &[4, 0, 0, 0]);
        m.wr32(Us(0x5b00b0).at(), 0xffff_fd66);
        let kept = m.rd32(Us(0x4f5ecc).at() + 4 * k);
        m.wr32(Us(0x4f5ec4).at(), kept);
        call_regs(c, Us(0x475168).at(), [k, m.rd32(v), 4 * k + 4, e]);
        let kept = m.rd32(Us(0x4f5ec4).at());
        m.wr32(Us(0x4f5ecc).at() + 4 * k, kept);
        glide(c, 0x4e225e, &[0]);
        glide(c, 0x4e22dc, &[1]);
        call_regs(
            c,
            Us(0x4a07b0).at(),
            [0xffff_aaaa, m.rd32(v), 4 * k + 4, u32::MAX],
        );
        cleared();
    }
}
