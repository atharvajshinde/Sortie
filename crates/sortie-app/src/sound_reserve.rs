//! Keeps enough sound in reserve on Linux.
//!
//! SDL asks PulseAudio (or PipeWire in its place) to hold one mixing block,
//! 23 ms. A block that comes a little late then leaves a hole, heard as
//! stutter. Larger blocks do not help, as each late one leaves a longer hole;
//! several small blocks in reserve do. SDL has no setting for that, but the
//! sound library reads one from the environment.

#[cfg(any(target_os = "linux", test))]
use std::ffi::OsStr;

#[cfg(any(target_os = "linux", test))]
/// Read by the PulseAudio client library when a stream opens.
const RESERVE_VAR: &str = "PULSE_LATENCY_MSEC";
#[cfg(any(target_os = "linux", test))]
/// About three and a half mixing blocks, in milliseconds.
const RESERVE_MS: &str = "80";

#[cfg(any(target_os = "linux", test))]
/// The reserve to ask for, unless the player has already chosen one.
fn reserve_to_set(current: Option<&OsStr>) -> Option<&'static str> {
    current.is_none().then_some(RESERVE_MS)
}

/// Starts the program again in the same process with the reserve set, because
/// changing the environment of a running program is `unsafe`. Returns if there
/// is nothing to set or it cannot be done; the game then runs without it.
#[cfg(target_os = "linux")]
pub fn ensure() {
    use std::os::unix::process::CommandExt;

    let Some(ms) = reserve_to_set(std::env::var_os(RESERVE_VAR).as_deref()) else {
        return;
    };
    let Ok(program) = std::env::current_exe() else {
        return;
    };
    let mut args = std::env::args_os();
    let mut again = std::process::Command::new(program);
    if let Some(name) = args.next() {
        again.arg0(name);
    }
    // The new program finds the variable set, so this happens only once.
    let error = again.args(args).env(RESERVE_VAR, ms).exec();
    tracing::warn!("sound may stutter: could not restart with a larger reserve ({error})");
}

/// Other systems keep their own reserve.
#[cfg(not(target_os = "linux"))]
pub fn ensure() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reserve_is_set_once_and_never_over_the_players_own() {
        assert_eq!(reserve_to_set(None), Some("80"));
        assert_eq!(reserve_to_set(Some(OsStr::new(RESERVE_MS))), None);
        assert_eq!(reserve_to_set(Some(OsStr::new("30"))), None);
    }
}
