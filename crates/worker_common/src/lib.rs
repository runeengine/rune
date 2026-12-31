//! What the servers of this repository share when they run on Cloudflare Workers.
#![cfg(target_family = "wasm")]

pub mod log;
mod service;
mod settings;

pub use service::ServiceTransport;
pub use settings::Settings;
