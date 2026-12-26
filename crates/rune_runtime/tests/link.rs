//! Linking this build of `rune-rt` as a toolchain, as `rune toolchain link` does.

use rune_toolchain::{
    EXIT_FAILURE, Launch, METADATA_ARG, Override, Reason, Request, SUPPORTED_CONTRACTS, Toolchains,
};
use std::path::Path;

fn runtime() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_rune-rt"))
}

#[test]
fn describes_itself() {
    let output = std::process::Command::new(runtime())
        .arg(METADATA_ARG)
        .output()
        .unwrap();
    assert!(output.status.success());
    let metadata: toml::Table = String::from_utf8(output.stdout).unwrap().parse().unwrap();
    assert_eq!(
        metadata["version"].as_str(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(
        Path::new(metadata["executable"].as_str().unwrap()),
        runtime().file_name().unwrap()
    );
}

#[test]
fn links_and_starts_a_local_build() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path().join("toolchains"));
    let build_dir = runtime().parent().unwrap();

    let linked = toolchains.link("dev", build_dir).unwrap();
    assert_eq!(linked.link.as_deref(), Some("dev"));
    assert_eq!(linked.version.to_string(), env!("CARGO_PKG_VERSION"));
    assert_eq!(linked.contracts, SUPPORTED_CONTRACTS.collect::<Vec<_>>());
    assert_eq!(linked.executable, runtime());

    // Picked by name only: not by the version it reports.
    let request = Request {
        override_toolchain: Some(Override::Link("dev".into())),
        ..Default::default()
    };
    let selection = toolchains.select(&request).unwrap().unwrap();
    assert_eq!(selection.reason, Reason::Override);
    assert_eq!(selection.toolchain, linked);
    assert_eq!(toolchains.select(&Request::default()).unwrap(), None);

    // Started through the contract. The project has no rune.toml, so it stops before
    // opening a window.
    let project = tempfile::tempdir().unwrap();
    let launch = Launch {
        project_dir: project.path().to_path_buf(),
        minimal: true,
        debug: false,
        args: Vec::new(),
        mods: None,
    };
    let status = selection
        .toolchain
        .command(&launch)
        .unwrap()
        .output()
        .unwrap();
    assert_eq!(status.status.code(), Some(i32::from(EXIT_FAILURE)));
}
