//! Boxed futures, which are `Send` in WebAssembly too.

use std::future::Future;
use std::pin::Pin;

/// A boxed future, for what is chosen at run time.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Boxes a future, which may make HTTP requests.
///
/// In WebAssembly, requests hold JavaScript values, which are not `Send`. They never leave
/// their thread: Cloudflare Workers have a single one.
pub(crate) fn boxed<'a, T>(future: impl Future<Output = T> + MaybeSend + 'a) -> BoxFuture<'a, T> {
    #[cfg(target_family = "wasm")]
    let future = send_wrapper::SendWrapper::new(future);
    Box::pin(future)
}

/// `Send`, but for WebAssembly (see [`boxed`]).
#[cfg(not(target_family = "wasm"))]
pub(crate) use Send as MaybeSend;
#[cfg(target_family = "wasm")]
pub(crate) trait MaybeSend {}
#[cfg(target_family = "wasm")]
impl<T> MaybeSend for T {}
