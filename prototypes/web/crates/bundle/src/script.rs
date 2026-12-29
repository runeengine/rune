//! Makes JavaScript of TypeScript, by leaving out the types. Nothing here checks them: `npm run
//! types` does.

use crate::{Result, at};
use oxc::allocator::Allocator;
use oxc::codegen::Codegen;
use oxc::diagnostics::OxcDiagnostic;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{TransformOptions, Transformer, TypeScriptOptions};
use std::fs;
use std::path::Path;

/// Writes the TypeScript module `from` as JavaScript to `to`.
pub fn build(from: &Path, to: &Path) -> Result<()> {
    let source = fs::read_to_string(from).map_err(|e| at(from, e))?;
    let script = strip(from, &source).map_err(|e| at(from, e))?;
    fs::write(to, script).map_err(|e| at(to, e))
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
