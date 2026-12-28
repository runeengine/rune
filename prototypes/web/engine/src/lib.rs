//! The wasmtime settings for running mods in a browser, shared by the compiler and the runtime:
//! wasmtime refuses a component compiled with others.

use std::cell::Cell;
use wasmtime::Config;

/// Settings for the Pulley interpreter, on a host with neither virtual memory nor signals.
pub fn config() -> Config {
    let mut config = Config::new();
    config
        .target("pulley32")
        .expect("pulley32 is a target wasmtime knows");
    config
        .wasm_component_model(true)
        .memory_init_cow(false)
        .memory_reservation(0)
        .memory_reservation_for_growth(0)
        .memory_guard_size(0)
        .signals_based_traps(false);
    config
}

// What wasmtime asks of a platform it does not know (its `sys/custom/capi.rs`).
thread_local! {
    static SLOTS: [Cell<*mut u8>; 8] = const { [const { Cell::new(std::ptr::null_mut()) }; 8] };
}

#[unsafe(no_mangle)]
extern "C" fn wasmtime_tls_get(slot: usize) -> *mut u8 {
    SLOTS.with(|slots| slots[slot].get())
}

#[unsafe(no_mangle)]
extern "C" fn wasmtime_tls_set(slot: usize, value: *mut u8) {
    SLOTS.with(|slots| slots[slot].set(value));
}
