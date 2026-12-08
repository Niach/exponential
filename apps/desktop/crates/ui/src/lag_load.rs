//! #EXP-2555 (DEV-ONLY, the lag rig): `EXP_LAG_BG_STRESS=<n>` keeps `n` of
//! the app's own background workers busy for the whole run, the way a sync
//! burst, an index rebuild or an engine run holds them. `lag-window.sh`'s
//! `own` mode measures input-to-paint against it: the UI thread must win
//! against the app's own background work (`thread_priority`, the vendored
//! gpui dispatchers). Unset (every real run) = nothing happens.

use gpui::App;

pub(crate) fn start(cx: &mut App) {
    let Some(n) = std::env::var("EXP_LAG_BG_STRESS").ok().and_then(|n| n.parse::<usize>().ok()) else { return };
    log::warn!("lag rig: {n} busy background tasks (EXP_LAG_BG_STRESS)");
    for _ in 0..n {
        cx.background_executor()
            .spawn(async {
                let mut x = 0u64;
                loop {
                    x = std::hint::black_box(x.wrapping_mul(6364136223846793005).wrapping_add(1));
                }
            })
            .detach();
    }
}
