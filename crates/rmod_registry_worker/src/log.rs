//! What the registry logs, on the Worker's console.

use std::io;
use tracing::Level;

/// Sends what is logged from now on, but debug messages, to the console.
pub fn start() {
    tracing_subscriber::fmt()
        .with_max_level(Level::INFO)
        .with_ansi(false)
        // Cloudflare adds the time, and there is no clock here but JavaScript's.
        .without_time()
        .with_writer(|| Line(Vec::new()))
        .init();
}

/// One event, sent to the console when it is complete.
struct Line(Vec<u8>);

impl io::Write for Line {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        worker::console_log!("{}", String::from_utf8_lossy(&self.0).trim_end());
    }
}
