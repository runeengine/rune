//! The keyword that says that a string in a config or a component is the path of an asset of the project (see
//! `docs/spec/rmod.md`).

/// The keyword. Its value is one of the kinds below, what the asset has to be.
pub const ASSET_KEYWORD: &str = "x-rmod-asset";

/// The kind of assets that are images. Every runtime reads PNG and JPEG, and may read others.
pub const ASSET_IMAGE: &str = "image";
/// The kind of assets that can be anything.
pub const ASSET_FILE: &str = "file";

/// Checks the keyword with `value` in a schema.
#[cfg(feature = "config")]
pub(crate) fn check(value: &serde_json::Value) -> Result<(), String> {
    if matches!(value.as_str(), Some(ASSET_IMAGE | ASSET_FILE)) {
        return Ok(());
    }
    Err(format!(
        "{value} is no kind of asset, but only `{ASSET_IMAGE}`, `{ASSET_FILE}`"
    ))
}
