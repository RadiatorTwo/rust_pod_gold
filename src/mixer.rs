//! The sound mixer, with the MMX version's effects and its Dolby Surround.
//!
//! The 3dfx version mixes in hand-written asm (0x4dc10a): the voices, then for every effect mode
//! but 0 one echo (3002 frames, feedback 1/2). The MMX version (PODMMX.EXE) has its own mixer
//! with an effect for each mode the tracks set ("lance reverb force N" sound events, type 12,
//! setter 0x4c5ed8) and a Dolby Surround mix when the game's "Dolby" option is on; the 3dfx
//! version reads that option and does nothing with it. This mixer does what the MMX one does:
//!
//! - modes 1..4: a comb reverb, 4096 frames late (2048 for mode 4), feedback 3/4, 1/2, 1/4, 1/2;
//! - mode 5: a flanger, its delay sweeping between 256 and 2048 frames, subtracted;
//! - mode 6: an echo, 4096 frames late, feedback 1/2 (the MMX mixer only echoes the voices sent
//!   to it, and no voice is: it was silent there; here the whole mix is echoed);
//! - Dolby: each voice's level +0x44 (0..128) of it goes to a surround channel instead of the
//!   front; the surround is band-limited (100..7000 Hz) and turned by 90° (a 32-tap FIR) and
//!   matrixed as Lt = L + S, Rt = R - S, which a Pro Logic decoder steers to the rear.
//!
//! The original's glitches are not kept: the asm skipped a source sample a call and lost the
//! overshoot at a loop, the MMX mixers played groups of samples backwards, skipped blocks at a
//! loop and merged two samples in the FIR; both clipped after each voice (here once).
//!
//! The mixer runs on the sound thread, ~100 times a second, 220 frames (22050 Hz, 16-bit
//! stereo) each time, holding the game's sound mutex [0x4fbd58].

use recomp::rt::{Cpu, EAX, ESI, ESP, call_original};
use recomp::ver::Us;
use std::sync::Mutex;
use win32::platform::mem;
use win32::platform::setting::Setting;

/// The mixer: esi = the output buffer, eax = its size in bytes. Keeps all registers.
pub const MIX: Us = Us(0x4dc10a);

/// The sound's start (waveOutOpen, then [BUFFERS] silent buffers written).
pub const SOUND_OPEN: Us = Us(0x4c4d40);
/// How many buffers of 10 ms the game keeps written ahead: each one mixed when one is done, so
/// what it mixes is heard that much later. The game's 100 made every sound a second late.
const BUFFERS: Us = Us(0x4ed268);
/// The port's: 60 ms ahead, enough for the render lock the sound thread waits for (held up to
/// ~55 ms while the game loads).
const FEW_BUFFERS: u32 = 6;

pub static LOW_LATENCY: Setting = Setting::new("LowSoundLatency", "LOW_SOUND_LATENCY", true);

pub fn sound_open(c: &mut Cpu) {
    if LOW_LATENCY.get() {
        mem().wr32(BUFFERS.at(), FEW_BUFFERS);
    }
    call_original(c, SOUND_OPEN.at());
}

/// The processor's kind (2: with MMX), asked only by the reading of the "Dolby" option
/// (0x46d5d3): without MMX the option stays off.
pub const CPU_KIND: Us = Us(0x486a10);

/// The mixer does the MMX version's Dolby: the option goes on whatever the processor.
pub fn cpu_kind(c: &mut Cpu) {
    c.r[EAX] = 2;
    c.r[ESP] += 4;
}

/// The effect mode's setter (eax = 0..6), called by the tracks' sound events of type 12.
pub const SET_EFFECT_MODE: Us = Us(0x4c5ed8);

/// Notes in the log which mode a track sets.
pub fn set_effect_mode(c: &mut Cpu) {
    eprintln!("sound effect mode {}", c.r[EAX]);
    call_original(c, SET_EFFECT_MODE.at());
}

/// The voices: from [VOICES_BEGIN] to [VOICES_END], VOICE bytes each.
const VOICES_BEGIN: Us = Us(0x4ed288);
const VOICES_END: Us = Us(0x4ed28c);
const VOICE: u32 = 0x84;
/// The effect mode, 0..6 (0x4c5ed8).
const EFFECT_MODE: Us = Us(0x4f6314);
/// The game's "Dolby" option (0x46d508, menu 0x43943c / 0x4394d0).
const DOLBY: Us = Us(0x500f70);
/// What the asm counted: the voices mixed and the voices playing (nothing reads them).
const STAT_MIXED: Us = Us(0x4fbd3c);
const STAT_ACTIVE: Us = Us(0x4fbd40);

// A voice's fields. Positions are 24.8 fixed point in samples.
const POS: u32 = 0x00;
const STEP: u32 = 0x04;
const END: u32 = 0x08;
const LOOP_START: u32 = 0x0c;
/// 16-bit mono samples.
const DATA: u32 = 0x10;
const VOLUME: u32 = 0x14;
/// 0..128, 64 the middle; high is left.
const PAN: u32 = 0x20;
const LOOPS: u32 = 0x28;
const ACTIVE: u32 = 0x2c;
/// Chosen to be heard in this buffer (at most 10 voices, 0x4c4a78).
const MIXED: u32 = 0x40;
/// The part (0..128) that goes to the surround channel.
const SURROUND: u32 = 0x44;
/// The step's change per buffer while a glide goes on, for STEP_GLIDE_LEFT buffers.
const STEP_GLIDE: u32 = 0x4c;
/// 8 counts of buffers between the game's changes of the step, the one counted now at
/// [COUNT_INDEX] (0x4c5b4c makes the glides from them).
const COUNTS: u32 = 0x50;
const COUNT_INDEX: u32 = 0x70;
const STEP_GLIDE_LEFT: u32 = 0x74;

/// The rings' size in frames (the MMX version's 0x8000 bytes).
const RING: usize = 8192;
/// The flanger's delay range and step (frames), changed every SWEEP_FRAMES frames.
const SWEEP_MIN: usize = 256;
const SWEEP_MAX: usize = 2048;
const SWEEP_STEP: isize = 2;
const SWEEP_FRAMES: u32 = 400;
const TAPS: usize = 32;

type Frame = [i32; 2];

struct State {
    /// The reverbs' and the echo's ring and place (shared, as in the MMX version).
    reverb: Vec<Frame>,
    reverb_at: usize,
    flanger: Vec<Frame>,
    flanger_at: usize,
    flanger_delay: usize,
    flanger_step: isize,
    flanger_tick: u32,
    /// The last TAPS surround samples.
    surround_history: [i32; TAPS],
    fir: [i32; TAPS],
    front: Vec<Frame>,
    surround: Vec<i32>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

pub fn mix(c: &mut Cpu) {
    let m = mem();
    let out = c.r[ESI];
    let frames = (c.r[EAX] / 4) as usize;
    let mut guard = STATE.lock().unwrap();
    let st = guard.get_or_insert_with(State::new);
    st.front.clear();
    st.front.resize(frames, [0; 2]);
    st.surround.clear();
    st.surround.resize(frames, 0);
    let dolby = m.rd32(DOLBY.at()) != 0;

    let (mut mixed, mut active) = (0, 0);
    let mut v = m.rd32(VOICES_BEGIN.at());
    let end = m.rd32(VOICES_END.at());
    while frames > 0 && v < end {
        if m.rd32(v + ACTIVE) != 0 {
            active += 1;
            account(v);
            if m.rd32(v + MIXED) != 0 {
                mixed += 1;
                voice(v, &mut st.front, &mut st.surround, dolby);
            } else {
                skip(v, frames as u32);
            }
        }
        v += VOICE;
    }
    m.wr32(STAT_MIXED.at(), mixed);
    m.wr32(STAT_ACTIVE.at(), active);

    for f in st.front.iter_mut() {
        *f = [sat(f[0]), sat(f[1])];
    }
    match m.rd32(EFFECT_MODE.at()) {
        1 => st.reverb(4096, 3),
        2 => st.reverb(4096, 2),
        3 => st.reverb(4096, 1),
        4 => st.reverb(2048, 2),
        5 => st.flange(),
        6 => st.echo(),
        _ => {}
    }
    if dolby {
        st.matrix();
    }
    for (i, f) in st.front.iter().enumerate() {
        m.wr16(out + 4 * i as u32, f[0] as i16 as u16);
        m.wr16(out + 4 * i as u32 + 2, f[1] as i16 as u16);
    }
    c.r[ESP] += 4;
}

/// Debug command "effect" (Shift+F1): the next effect mode, as the tracks' sound events set it.
#[cfg(feature = "cheats")]
pub fn next_effect(_: &mut Cpu) {
    let m = mem();
    let mode = (m.rd32(EFFECT_MODE.at()) + 1) % 7;
    m.wr32(EFFECT_MODE.at(), mode);
    eprintln!("effect mode {mode}");
}

fn sat(x: i32) -> i32 {
    x.clamp(i16::MIN as i32, i16::MAX as i32)
}

/// The asm's bookkeeping for a playing voice: the count for the glides and a glide's step.
fn account(v: u32) {
    let m = mem();
    let k = m.rd32(v + COUNT_INDEX).min(8);
    let at = v + COUNTS + 4 * k;
    m.wr32(at, m.rd32(at).wrapping_add(1));
    let left = m.rd32(v + STEP_GLIDE_LEFT);
    m.wr32(v + STEP_GLIDE_LEFT, left.wrapping_sub(1));
    if left != 0 {
        m.wr32(
            v + STEP,
            m.rd32(v + STEP).wrapping_add(m.rd32(v + STEP_GLIDE)),
        );
    } else {
        m.wr32(v + STEP_GLIDE, 0);
    }
}

/// A voice not heard this time goes on in its sample as if it were.
fn skip(v: u32, frames: u32) {
    let m = mem();
    let pos = m.rd32(v + POS);
    if pos < m.rd32(v + END) {
        m.wr32(
            v + POS,
            pos.wrapping_add(frames.wrapping_mul(m.rd32(v + STEP))),
        );
    } else if m.rd32(v + LOOPS) != 0 {
        m.wr32(v + POS, m.rd32(v + LOOP_START));
    } else {
        m.wr32(v + ACTIVE, 0);
    }
}

/// Mix a voice in: the nearest sample, as the game's mixers do.
fn voice(v: u32, front: &mut [Frame], surround: &mut [i32], dolby: bool) {
    let m = mem();
    let data = m.rd32(v + DATA);
    let (step, end, loop_start) = (m.rd32(v + STEP), m.rd32(v + END), m.rd32(v + LOOP_START));
    let loops = m.rd32(v + LOOPS) != 0;
    let volume = m.rd32(v + VOLUME) as i32 as i64;
    let pan = (m.rd32(v + PAN) as i32).clamp(0, 128) as i64;
    let lv = if dolby {
        (m.rd32(v + SURROUND) as i32).clamp(0, 128) as i64
    } else {
        0
    };
    // gain = sample * g >> 21: the asm's sample * volume * pan / 16384 for the front.
    let left = volume * pan * (128 - lv);
    let right = volume * (128 - pan) * (128 - lv);
    let back = volume * lv * 64;
    let mut pos = m.rd32(v + POS);
    for (f, s) in front.iter_mut().zip(surround.iter_mut()) {
        if pos >= end {
            if !loops || end <= loop_start {
                m.wr32(v + ACTIVE, 0);
                break;
            }
            pos = loop_start + (pos - end) % (end - loop_start);
        }
        let x = m.rd16(data + 2 * (pos >> 8)) as i16 as i64;
        f[0] += (x * left >> 21) as i32;
        f[1] += (x * right >> 21) as i32;
        *s += (x * back >> 21) as i32;
        pos = pos.wrapping_add(step);
    }
    m.wr32(v + POS, pos);
}

impl State {
    fn new() -> State {
        State {
            reverb: vec![[0; 2]; RING],
            reverb_at: 0,
            flanger: vec![[0; 2]; RING],
            flanger_at: 0,
            flanger_delay: SWEEP_MIN,
            flanger_step: SWEEP_STEP,
            flanger_tick: SWEEP_FRAMES,
            surround_history: [0; TAPS],
            fir: fir(),
            front: Vec::new(),
            surround: Vec::new(),
        }
    }

    /// Modes 1..4 (0x4c7981): the mix plus the ring `delay` frames ago; the ring keeps the
    /// result times `keep`/4 (a comb: every echo fainter).
    fn reverb(&mut self, delay: usize, keep: i32) {
        let size = 2 * delay;
        for f in self.front.iter_mut() {
            let at = self.reverb_at % size;
            let past = self.reverb[(at + delay) % size];
            for ch in 0..2 {
                let x = sat(f[ch] + past[ch]);
                f[ch] = x;
                self.reverb[at][ch] = match keep {
                    3 => x - (x >> 2),
                    2 => x >> 1,
                    _ => x >> 2,
                };
            }
            self.reverb_at = (at + 1) % size;
        }
    }

    /// Mode 5 (0x4c7b14): the mix minus itself a sweeping time ago.
    fn flange(&mut self) {
        for f in self.front.iter_mut() {
            let past = self.flanger[(self.flanger_at + RING - self.flanger_delay) % RING];
            for ch in 0..2 {
                let x = sat(f[ch] - past[ch]);
                f[ch] = x;
                self.flanger[self.flanger_at][ch] = x >> 2;
            }
            self.flanger_at = (self.flanger_at + 1) % RING;
            self.flanger_tick -= 1;
            if self.flanger_tick == 0 {
                self.flanger_tick = SWEEP_FRAMES;
                if self.flanger_delay <= SWEEP_MIN {
                    self.flanger_step = SWEEP_STEP;
                } else if self.flanger_delay >= SWEEP_MAX {
                    self.flanger_step = -SWEEP_STEP;
                }
                self.flanger_delay = self.flanger_delay.saturating_add_signed(self.flanger_step);
            }
        }
    }

    /// Mode 6 (0x4c7be0): the echo of the mix, 4096 frames late, each one half as loud.
    fn echo(&mut self) {
        let size = RING;
        for f in self.front.iter_mut() {
            let at = self.reverb_at % size;
            let past = self.reverb[(at + size / 2) % size];
            for ch in 0..2 {
                let x = sat(f[ch] + past[ch]);
                self.reverb[at][ch] = x >> 1;
                f[ch] = x;
            }
            self.reverb_at = (at + 1) % size;
        }
    }

    /// Dolby Surround (0x4c81e1): the surround through the FIR, added to the left and taken from
    /// the right.
    fn matrix(&mut self) {
        for (f, &s) in self.front.iter_mut().zip(self.surround.iter()) {
            let h = &self.surround_history;
            let a: i32 = self.fir.iter().zip(h.iter()).map(|(c, x)| c * x).sum();
            let t = a >> 13;
            f[0] = sat(f[0] + t);
            f[1] = sat(f[1] - t);
            self.surround_history.copy_within(1.., 0);
            self.surround_history[TAPS - 1] = sat(s);
        }
    }
}

/// The MMX version's surround filter (made at its start by 0x4b97a8, type 5): a band-pass of
/// 100..7000 Hz at 22050 Hz convolved with a Hilbert transformer, 32 taps, scaled so that the
/// sum of their sizes is 32768. Tap 31 is for the newest sample.
fn fir() -> [i32; TAPS] {
    use std::f64::consts::PI;
    let (f1, f2) = (100.0 / 11025.0, 7000.0 / 11025.0);
    let band = |m: i32| {
        if m == 0 {
            f2 - f1
        } else {
            let m = m as f64;
            ((f2 * PI * m).sin() - (f1 * PI * m).sin()) / (m * PI)
        }
    };
    let h: Vec<f64> = (-16..16)
        .map(|n: i32| {
            (-128..128)
                .filter(|m| (m - n) % 2 != 0)
                .map(|m| band(m) * (-4.0 / (PI * (m - n) as f64)))
                .sum()
        })
        .collect();
    let total: f64 = h.iter().map(|x| x.abs()).sum();
    let mut c = [0; TAPS];
    for (c, h) in c.iter_mut().zip(h) {
        *c = (h * 32768.0 / total) as i32;
    }
    c
}

#[cfg(test)]
mod tests {
    #[test]
    fn fir_is_the_mmx_versions() {
        // the MMX version's taps (its pi is 3.1415: a step or so apart at most)
        let mmx = [
            -5, -240, -572, -77, -207, -762, -216, -164, -1045, -495, -114, -1585, -1201, -58,
            -3570, -6067, 0, 6067, 3570, 58, 1201, 1585, 114, 495, 1045, 164, 216, 762, 207, 77,
            572, 240,
        ];
        for (a, b) in super::fir().iter().zip(mmx) {
            assert!((a - b).abs() <= 3, "{a} {b}");
        }
    }
}
