//! What the core needs to know about the game that runs: the prefix of its environment
//! switches (`FCOP_` for Future Cop: `FCOP_COUNT`, `FCOP_TRACE_API`...) and what CPUID
//! reports. Set once at start.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static PREFIX: OnceLock<&'static str> = OnceLock::new();

/// The switches' prefix, e.g. "FCOP" (without the underscore). Before the first `env`.
pub fn set_env_prefix(p: &'static str) {
    let _ = PREFIX.set(p);
}

/// The prefix ("RECOMP" if none was set).
pub fn env_prefix() -> &'static str {
    PREFIX.get().copied().unwrap_or("RECOMP")
}

/// The full name of a switch: `env_name("COUNT")` = "FCOP_COUNT".
pub fn env_name(name: &str) -> String {
    format!("{}_{name}", env_prefix())
}

/// A switch's value, if set.
pub fn env(name: &str) -> Option<String> {
    std::env::var(env_name(name)).ok()
}

/// Is the switch set to something other than "" and "0"?
pub fn env_on(name: &str) -> bool {
    env(name).is_some_and(|v| !v.is_empty() && v != "0")
}

static CPUID_MMX: AtomicBool = AtomicBool::new(true);

/// Whether CPUID reports MMX (edx bit 23). On by default: all of MMX is lifted (`lift/mmx.rs`),
/// and games and their libraries take their faster MMX paths. Off only to measure the
/// difference (A/B), never to keep a game on its plain path.
pub fn set_cpuid_mmx(on: bool) {
    CPUID_MMX.store(on, Ordering::Relaxed);
}

/// Does CPUID report MMX? `--no-mmx` turns it off for an A/B measurement.
pub fn cpuid_mmx() -> bool {
    CPUID_MMX.load(Ordering::Relaxed) && env("NO_MMX").is_none()
}
