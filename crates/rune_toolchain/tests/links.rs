//! Links without a runtime to start. Linking a real `rune-rt` is tested in
//! `rune_runtime`, which builds one.

use rune_toolchain::{Error, Link, Override, Request, Toolchains, is_valid_link_name};
use std::path::Path;

fn write_link(root: &Path, name: &str, dir: &Path) {
    let links = root.join("links");
    std::fs::create_dir_all(&links).unwrap();
    let path = toml::Value::String(dir.to_string_lossy().into_owned());
    std::fs::write(
        links.join(format!("{name}.toml")),
        format!("path = {path}\n"),
    )
    .unwrap();
}

#[test]
fn link_names() {
    for name in ["dev", "my-fork", "dev_2", "local1"] {
        assert!(is_valid_link_name(name), "{name}");
    }
    // Versions and requirements, and what is not a safe file name.
    for name in [
        "", "0.3", "1", "x", "*", "Dev", "2dev", "-dev", "my fork", "../dev",
    ] {
        assert!(!is_valid_link_name(name), "{name}");
    }
}

#[test]
fn overrides_are_versions_or_links() {
    assert_eq!(
        "0.4".parse::<Override>().unwrap(),
        Override::Version("0.4".parse().unwrap())
    );
    assert_eq!(
        "=0.3.1".parse::<Override>().unwrap(),
        Override::Version("=0.3.1".parse().unwrap())
    );
    assert_eq!(
        "dev".parse::<Override>().unwrap(),
        Override::Link("dev".into())
    );
    assert!(matches!(
        "Dev".parse::<Override>(),
        Err(Error::InvalidOverride(_))
    ));
}

#[test]
fn lists_links_without_starting_them() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path());
    assert!(toolchains.links().unwrap().is_empty());

    let build = temp.path().join("build");
    write_link(temp.path(), "dev", &build);
    write_link(temp.path(), "alpha", &build);
    // Not links: another file, and a name that cannot name one.
    std::fs::write(temp.path().join("links/notes.txt"), "").unwrap();
    write_link(temp.path(), "0.3", &build);

    let links = toolchains.links().unwrap();
    let names: Vec<_> = links.iter().map(|link| link.name.as_str()).collect();
    assert_eq!(names, ["alpha", "dev"]);
    assert_eq!(
        toolchains.get_link("dev").unwrap(),
        Some(Link {
            name: "dev".into(),
            dir: build
        })
    );
    // Links are not installed toolchains.
    assert!(toolchains.list().unwrap().is_empty());
}

#[test]
fn unlinks() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path());
    let build = temp.path().join("build");
    std::fs::create_dir_all(&build).unwrap();
    write_link(temp.path(), "dev", &build);

    assert!(toolchains.unlink("dev").unwrap());
    assert!(!toolchains.unlink("dev").unwrap());
    assert_eq!(toolchains.get_link("dev").unwrap(), None);
    // The build is left alone.
    assert!(build.is_dir());
}

#[test]
fn refuses_to_link_without_a_runtime() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path().join("toolchains"));

    assert!(matches!(
        toolchains.link("0.3", temp.path()),
        Err(Error::InvalidLinkName(_))
    ));
    assert!(matches!(
        toolchains.link("dev", temp.path()),
        Err(Error::Runtime { .. })
    ));
    assert!(toolchains.links().unwrap().is_empty());
}

#[test]
fn selecting_a_link_needs_it() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path());
    let request = Request {
        override_toolchain: Some(Override::Link("dev".into())),
        ..Default::default()
    };
    assert!(matches!(
        toolchains.select(&request),
        Err(Error::UnknownLink(name)) if name == "dev"
    ));

    // A link whose build has gone away.
    write_link(temp.path(), "dev", &temp.path().join("gone"));
    assert!(matches!(
        toolchains.select(&request),
        Err(Error::Runtime { .. })
    ));
}
