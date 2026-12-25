//! How much may be asked of the network before it's needed.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static PAID: AtomicBool = AtomicBool::new(false);
static FREELY: AtomicBool = AtomicBool::new(false);
static GONE: AtomicBool = AtomicBool::new(false);
static AWAY: AtomicBool = AtomicBool::new(false);
static SHOWN: AtomicBool = AtomicBool::new(false);

/// What the system says of the network: `paid` by the amount, as a phone's own, or none at all.
pub fn network(paid: bool, gone: bool) {
    PAID.store(paid, Relaxed);
    GONE.store(gone, Relaxed);
}
/// The person said not to look after it.
pub fn freely(on: bool) {
    FREELY.store(on, Relaxed);
}
/// Only what is really going to be heard or seen.
pub fn frugal() -> bool {
    PAID.load(Relaxed) && !FREELY.load(Relaxed)
}
/// Nobody looks at the app: it's behind others, or the screen is off.
pub fn away(on: bool) {
    AWAY.store(on, Relaxed);
}
pub fn is_away() -> bool {
    AWAY.load(Relaxed)
}
/// What sounds is told to Spotify all the time, so its own app and the other devices show it.
pub fn shown(on: bool) {
    SHOWN.store(on, Relaxed);
}
/// What sounds in a phone is its own: told, Spotify's app in that same phone would put its card
/// before ours, and stay awake for it.
pub fn discreet() -> bool {
    cfg!(target_os = "android") && !SHOWN.load(Relaxed)
}
/// Every how many seconds what other devices play is asked for. They say so themselves when
/// something changes: this is only for what got lost.
pub fn look_again(remote: bool) -> u64 {
    match (cfg!(target_os = "android"), AWAY.load(Relaxed), remote) {
        (true, true, _) => 300,
        (true, false, true) => 15,
        (true, false, false) => 60,
        (false, _, true) => 6,
        (false, _, false) => 30,
    }
}
pub fn gone() -> bool {
    GONE.load(Relaxed)
}
/// How many songs after the next one are made ready. A phone is carried around, and what is
/// passed by was downloaded for nothing.
pub fn beyond(quick: bool) -> usize {
    match (cfg!(target_os = "android"), quick) {
        _ if frugal() => 0,
        (true, _) => 1,
        (false, true) => 5,
        (false, false) => 2,
    }
}
/// Where a song has to be for the next one to be brought: one that's being passed by isn't
/// going to be heard to its end.
pub fn next_from(position: u64, duration: u64) -> bool {
    let from = if frugal() { 30_000 } else if cfg!(target_os = "android") { 5_000 } else { 250 };
    position >= from || duration.saturating_sub(position) <= if frugal() { 25_000 } else { 12_000 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paid_data_brings_only_what_will_be_heard() {
        network(true, false);
        assert!(frugal() && beyond(true) == 0);
        assert!(!next_from(5_000, 200_000) && next_from(31_000, 200_000) && next_from(0, 20_000));
        freely(true);
        assert!(!frugal());
        freely(false);
        network(false, false);
        assert!(!frugal() && next_from(6_000, 200_000));
    }
}
