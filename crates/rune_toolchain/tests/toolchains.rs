use rune_toolchain::{Error, Reason, Request, Toolchains};
use semver::{Version, VersionReq};
use std::path::Path;

fn install(root: &Path, dir_name: &str, metadata: &str) {
    let dir = root.join(dir_name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("toolchain.toml"), metadata).unwrap();
}

fn install_version(root: &Path, version: &str, contracts: &str) {
    install(
        root,
        version,
        &format!(
            "version = \"{version}\"\ncontracts = {contracts}\nexecutable = \"bin/rune-rt\"\n"
        ),
    );
}

fn v(version: &str) -> Version {
    Version::parse(version).unwrap()
}

fn req(requirement: &str) -> Option<VersionReq> {
    Some(VersionReq::parse(requirement).unwrap())
}

fn setup() -> (tempfile::TempDir, Toolchains) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    install_version(root, "0.3.1", "[1]");
    install_version(root, "0.3.2", "[1]");
    install_version(root, "0.4.0", "[1]");
    let toolchains = Toolchains::new(root);
    (temp, toolchains)
}

fn selected(toolchains: &Toolchains, request: Request) -> Option<(Version, Reason)> {
    toolchains
        .select(&request)
        .unwrap()
        .map(|selection| (selection.toolchain.version, selection.reason))
}

#[test]
fn lists_installed_toolchains_oldest_first() {
    let (temp, toolchains) = setup();
    // Not toolchains: a temporary directory, a directory without metadata and a name that
    // is not exactly a version.
    std::fs::create_dir_all(temp.path().join(".tmp-install")).unwrap();
    std::fs::create_dir_all(temp.path().join("0.5.0")).unwrap();
    install(
        temp.path(),
        "v0.6.0",
        "version = \"0.6.0\"\ncontracts = [1]\nexecutable = \"rt\"\n",
    );

    let list = toolchains.list().unwrap();
    let versions: Vec<_> = list.iter().map(|t| t.version.to_string()).collect();
    assert_eq!(versions, ["0.3.1", "0.3.2", "0.4.0"]);
    assert_eq!(
        list[0].executable,
        temp.path().join("0.3.1").join("bin/rune-rt")
    );
}

#[test]
fn missing_root_has_no_toolchains() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path().join("toolchains"));
    assert!(toolchains.list().unwrap().is_empty());
    assert_eq!(selected(&toolchains, Request::default()), None);
}

#[test]
fn picks_newest_matching_requirement() {
    let (_temp, toolchains) = setup();
    let request = Request {
        requirement: req("0.3"),
        ..Default::default()
    };
    assert_eq!(
        selected(&toolchains, request),
        Some((v("0.3.2"), Reason::Newest))
    );
    assert_eq!(
        selected(&toolchains, Request::default()),
        Some((v("0.4.0"), Reason::Newest))
    );
}

#[test]
fn skips_yanked_releases_unless_nothing_else_matches() {
    let (_temp, toolchains) = setup();
    let request = Request {
        requirement: req("0.3"),
        yanked: [v("0.3.2")].into(),
        ..Default::default()
    };
    assert_eq!(
        selected(&toolchains, request),
        Some((v("0.3.1"), Reason::Newest))
    );

    // Only yanked ones match: the newest of them, said to be yanked.
    let request = Request {
        requirement: req("0.3"),
        yanked: [v("0.3.1"), v("0.3.2")].into(),
        ..Default::default()
    };
    assert_eq!(
        selected(&toolchains, request),
        Some((v("0.3.2"), Reason::Yanked))
    );
}

#[test]
fn override_wins() {
    let (_temp, toolchains) = setup();
    let request = Request {
        override_toolchain: Some("=0.3.1".parse().unwrap()),
        requirement: req("0.4"),
        yanked: [v("0.3.1")].into(),
    };
    assert_eq!(
        selected(&toolchains, request),
        Some((v("0.3.1"), Reason::Override))
    );

    let request = Request {
        override_toolchain: Some("0.9".parse().unwrap()),
        ..Default::default()
    };
    assert_eq!(selected(&toolchains, request), None);
}

#[test]
fn skips_toolchains_this_front_cannot_start() {
    let (temp, toolchains) = setup();
    install_version(temp.path(), "0.5.0", "[2, 3]");

    let toolchain = toolchains.get(&v("0.5.0")).unwrap().unwrap();
    assert_eq!(toolchain.contract(), None);
    assert_eq!(
        selected(&toolchains, Request::default()),
        Some((v("0.4.0"), Reason::Newest))
    );
}

#[test]
fn rejects_inconsistent_metadata() {
    let temp = tempfile::tempdir().unwrap();
    let toolchains = Toolchains::new(temp.path());

    install(
        temp.path(),
        "0.3.0",
        "version = \"0.3.1\"\ncontracts = [1]\nexecutable = \"rt\"\n",
    );
    assert!(matches!(
        toolchains.get(&v("0.3.0")),
        Err(Error::Invalid { .. })
    ));

    install(
        temp.path(),
        "0.3.0",
        "version = \"0.3.0\"\ncontracts = [1]\nexecutable = \"../rt\"\n",
    );
    assert!(matches!(
        toolchains.get(&v("0.3.0")),
        Err(Error::Invalid { .. })
    ));

    install(
        temp.path(),
        "0.3.0",
        "version = \"0.3.0\"\ncontracts = []\nexecutable = \"rt\"\n",
    );
    assert!(matches!(
        toolchains.get(&v("0.3.0")),
        Err(Error::Invalid { .. })
    ));

    install(
        temp.path(),
        "0.3.0",
        "version = \"0.3.0\"\nexecutable = \"rt\"\n",
    );
    assert!(matches!(
        toolchains.get(&v("0.3.0")),
        Err(Error::Parse { .. })
    ));
}

#[test]
fn accepts_unknown_fields_from_newer_runtimes() {
    let temp = tempfile::tempdir().unwrap();
    install(
        temp.path(),
        "0.3.0",
        "version = \"0.3.0\"\ncontracts = [1]\nexecutable = \"rt\"\nhost_api = \"0.2\"\n",
    );
    let toolchains = Toolchains::new(temp.path());
    assert!(toolchains.get(&v("0.3.0")).unwrap().is_some());
}

#[test]
fn removes_toolchains() {
    let (_temp, toolchains) = setup();
    assert!(toolchains.remove(&v("0.3.1")).unwrap());
    assert!(!toolchains.remove(&v("0.3.1")).unwrap());
    assert_eq!(toolchains.get(&v("0.3.1")).unwrap(), None);
    assert_eq!(toolchains.list().unwrap().len(), 2);
}

fn unused(
    toolchains: &Toolchains,
    requirements: &[Option<VersionReq>],
    yanked: &[&str],
) -> Vec<String> {
    let yanked = yanked.iter().map(|version| v(version)).collect();
    toolchains
        .unused(requirements.iter().map(Option::as_ref), &yanked)
        .unwrap()
        .into_iter()
        .map(|toolchain| toolchain.version.to_string())
        .collect()
}

#[test]
fn unused_keeps_what_each_requirement_and_no_requirement_picks() {
    let (_temp, toolchains) = setup();
    // Without known projects, only the newest is kept.
    assert_eq!(unused(&toolchains, &[], &[]), ["0.3.1", "0.3.2"]);
    assert_eq!(unused(&toolchains, &[req("0.3")], &[]), ["0.3.1"]);
    assert_eq!(unused(&toolchains, &[req("=0.3.1"), None], &[]), ["0.3.2"]);
    // A requirement nothing installed matches keeps nothing.
    assert_eq!(unused(&toolchains, &[req("0.5")], &[]), ["0.3.1", "0.3.2"]);
}

#[test]
fn unused_follows_yanked_releases() {
    let (_temp, toolchains) = setup();
    // 0.3.2 is yanked: `0.3` picks 0.3.1, and 0.4.0 is the newest.
    assert_eq!(unused(&toolchains, &[req("0.3")], &["0.3.2"]), ["0.3.2"]);
    // A yanked release is kept when it is the only one a requirement matches.
    assert_eq!(unused(&toolchains, &[req("0.4")], &["0.4.0"]), ["0.3.1"]);
}

#[test]
fn unused_includes_toolchains_this_front_cannot_start() {
    let (temp, toolchains) = setup();
    install_version(temp.path(), "0.5.0", "[999]");
    assert_eq!(
        unused(&toolchains, &[req("0.5")], &[]),
        ["0.3.1", "0.3.2", "0.5.0"]
    );
}

#[test]
fn remembers_and_forgets_projects() {
    let temp = tempfile::tempdir().unwrap();
    // The toolchains directory need not exist yet.
    let toolchains = Toolchains::new(temp.path().join("toolchains"));
    assert!(toolchains.known_projects().unwrap().is_empty());

    let a = temp.path().join("a");
    let b = temp.path().join("b");
    toolchains
        .remember_project(&a, req("0.3").as_ref())
        .unwrap();
    toolchains.remember_project(&b, None).unwrap();
    // Running again updates the requirement in place.
    toolchains
        .remember_project(&a, req("0.4").as_ref())
        .unwrap();
    let known = toolchains.known_projects().unwrap();
    let known: Vec<_> = known
        .iter()
        .map(|p| (p.dir.clone(), p.rune.clone()))
        .collect();
    assert_eq!(known, [(a.clone(), req("0.4")), (b.clone(), None)]);
    // The file is not taken for a toolchain.
    assert!(toolchains.list().unwrap().is_empty());

    toolchains.forget_projects(&[a]).unwrap();
    let known = toolchains.known_projects().unwrap();
    assert_eq!(known.len(), 1);
    assert_eq!(known[0].dir, b);
}
