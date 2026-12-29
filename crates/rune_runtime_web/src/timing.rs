//! Measures how long mods take, for `cargo xtask-web bench`.

use bevy::prelude::*;
use std::cell::Cell;
use wasm_bindgen::prelude::*;
use wasvy_runtime::prelude::ModSystemSet;

thread_local! {
    static BEGIN: Cell<f64> = const { Cell::new(0.0) };
    static TOTAL: Cell<(u32, f64)> = const { Cell::new((0, 0.0)) };
}

pub fn plugin(app: &mut App) {
    app.add_systems(
        Update,
        (
            (|| BEGIN.set(now())).before(ModSystemSet::All),
            (|| {
                let (frames, time) = TOTAL.get();
                TOTAL.set((frames + 1, time + now() - BEGIN.get()));
            })
            .after(ModSystemSet::All),
        ),
    );
}

fn now() -> f64 {
    let performance = web_sys::window().and_then(|window| window.performance());
    performance.expect("a page can tell the time").now()
}

/// How many frames there were since the last call, and the milliseconds that the systems of mods
/// in `Update` took in them.
#[wasm_bindgen]
pub fn mod_time() -> Vec<f64> {
    let (frames, time) = TOTAL.replace((0, 0.0));
    vec![frames.into(), time]
}
