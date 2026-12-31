/// The keywords that a runtime adds to JSON Schema in the schemas of configs. This crate knows none: whoever
/// checks for a runtime gives its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keywords<'a> {
    /// What the keywords of the runtime start with. All are refused but `asset`, so that new ones can
    /// get a meaning without changing that of schemas that are published.
    pub reserved: &'a [&'a str],
    pub asset: Option<AssetKeyword<'a>>,
}

/// A keyword that says that a string is the path of an asset of the project. Its value is one of
/// `kinds`, what the asset has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetKeyword<'a> {
    pub name: &'a str,
    pub kinds: &'a [&'a str],
}
