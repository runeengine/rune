/// The keywords that a runtime adds to JSON Schema in the schemas of configs. This crate knows none: whoever
/// checks for a runtime gives its own.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Keywords<'a> {
    /// What the keywords of the runtime start with. All are refused, so that there can be some later
    /// without changing the meaning of schemas that are published.
    pub reserved: &'a [&'a str],
}
