//! Makes JavaScript of TypeScript, by leaving out the types, and declarations, by leaving out the
//! rest. Nothing here checks the types: `cargo xtask-web types` does.

use super::bundle::at;
use crate::Result;
use oxc::allocator::Allocator;
use oxc::codegen::Codegen;
use oxc::diagnostics::OxcDiagnostic;
use oxc::isolated_declarations::{IsolatedDeclarations, IsolatedDeclarationsOptions};
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer, TypeScriptOptions};
use std::fs;
use std::path::Path;

/// Writes the TypeScript module `from` as JavaScript to `to`.
pub fn build(from: &Path, to: &Path) -> Result<()> {
    write(from, to, |source| strip(from, source))
}

/// Writes the types of what the TypeScript module `from` exports to `to`, a `.d.ts`. What it
/// exports has to say its types.
pub fn declare(from: &Path, to: &Path) -> Result<()> {
    write(from, to, declarations)
}

fn write(
    from: &Path,
    to: &Path,
    make: impl FnOnce(&str) -> std::result::Result<String, String>,
) -> Result<()> {
    let source = fs::read_to_string(from).map_err(|e| at(from, e))?;
    let made = make(&source).map_err(|e| at(from, e))?;
    fs::write(to, made).map_err(|e| at(to, e))
}

fn declarations(source: &str) -> std::result::Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::ts()).parse();
    check(parsed.diagnostics, source)?;
    let options = IsolatedDeclarationsOptions::default();
    let declared = IsolatedDeclarations::new(&allocator, options).build(&parsed.program);
    check(declared.diagnostics, source)?;
    Ok(Codegen::new().build(&declared.program).code)
}

fn strip(path: &Path, source: &str) -> std::result::Result<String, String> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::ts()).parse();
    check(parsed.diagnostics, source)?;
    let mut program = parsed.program;
    let analyzed = SemanticBuilder::new().with_enum_eval(true).build(&program);
    check(analyzed.diagnostics, source)?;
    let options = TransformOptions {
        typescript: TypeScriptOptions {
            // As `verbatimModuleSyntax` of tsconfig.json.
            only_remove_type_imports: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let transformed = Transformer::new(&allocator, path, &options)
        .build_with_scoping(analyzed.semantic.into_scoping(), &mut program);
    check(transformed.diagnostics, source)?;
    Ok(Codegen::new().build(&program).code)
}

fn check(
    diagnostics: impl IntoIterator<Item = OxcDiagnostic>,
    source: &str,
) -> std::result::Result<(), String> {
    let errors: Vec<_> = diagnostics
        .into_iter()
        .map(|e| format!("{:?}", e.with_source_code(source.to_owned())))
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}
