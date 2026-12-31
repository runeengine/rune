use scribe_resolver::{Batch, Candidate, Dependencies, Error, Fixed, Resolver, Source};
use semver::{Version, VersionReq};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// Mods in memory, each in one batch, with the newest version first.
#[derive(Default)]
struct Mods {
    versions: BTreeMap<String, Vec<(Version, Option<Dependencies>)>>,
    /// Those that were asked for.
    asked: RefCell<Vec<String>>,
}

fn dependencies(of: &[(&str, &str)]) -> Dependencies {
    of.iter()
        .map(|(name, req)| ((*name).to_owned(), VersionReq::parse(req).unwrap()))
        .collect()
}

impl Mods {
    fn add(mut self, name: &str, version: &str, needs: &[(&str, &str)]) -> Self {
        let versions = self.versions.entry(name.to_owned()).or_default();
        versions.push((version.parse().unwrap(), Some(dependencies(needs))));
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        self
    }

    fn add_unusable(mut self, name: &str, version: &str) -> Self {
        let versions = self.versions.entry(name.to_owned()).or_default();
        versions.insert(0, (version.parse().unwrap(), None));
        self
    }

    fn resolve_with(
        &self,
        fixed: &[Fixed],
        required: &[(&str, &str)],
    ) -> Result<Vec<String>, Error<String>> {
        let required: Vec<_> = required
            .iter()
            .map(|(name, req)| ((*name).to_owned(), VersionReq::parse(req).unwrap()))
            .collect();
        let picked = Resolver::new(self).resolve(fixed, &required)?;
        Ok(picked
            .into_iter()
            .map(|p| format!("{} {}", p.name, p.version))
            .collect())
    }

    fn resolve(&self, required: &[(&str, &str)]) -> Result<Vec<String>, Error<String>> {
        self.resolve_with(&[], required)
    }
}

impl Source for &Mods {
    type Id = usize;
    type Error = String;

    fn candidates(&self, name: &str, batch: usize) -> Result<Batch<usize>, String> {
        if name == "broken" {
            return Err("no answer".to_owned());
        }
        let Some(versions) = self.versions.get(name).filter(|_| batch == 0) else {
            return Ok(None);
        };
        self.asked.borrow_mut().push(name.to_owned());
        let candidates = versions.iter().enumerate();
        Ok(Some(
            candidates
                .map(|(id, (version, _))| Candidate {
                    version: version.clone(),
                    id,
                })
                .collect(),
        ))
    }

    fn dependencies(&self, name: &str, id: &usize) -> Result<Option<Dependencies>, String> {
        Ok(self.versions[name][*id].1.clone())
    }
}

#[test]
fn picks_the_first_that_fits_of_all_that_is_needed() {
    let mods = Mods::default()
        .add("enemies", "1.0.0", &[("paths", "1")])
        .add("paths", "1.0.0", &[])
        .add("paths", "1.4.0", &[("grid", "0.2")])
        .add("paths", "2.0.0", &[])
        .add("grid", "0.2.5", &[])
        .add("other", "1.0.0", &[]);
    assert_eq!(
        mods.resolve(&[("enemies", "1")]).unwrap(),
        ["enemies 1.0.0", "grid 0.2.5", "paths 1.4.0"]
    );
    assert!(mods.resolve(&[]).unwrap().is_empty());
}

#[test]
fn a_mod_is_picked_once_for_all_that_need_it() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("shared", ">=1.0, <1.3")])
        .add("b", "1.0.0", &[("shared", "1.1")])
        .add("shared", "1.0.0", &[])
        .add("shared", "1.2.0", &[])
        .add("shared", "1.3.0", &[]);
    let expected = ["a 1.0.0", "b 1.0.0", "shared 1.2.0"];
    assert_eq!(mods.resolve(&[("a", "1"), ("b", "1")]).unwrap(), expected);
    // Whichever is looked at first.
    let required = [("shared", "1"), ("b", "1"), ("a", "1")];
    assert_eq!(mods.resolve(&required).unwrap(), expected);
}

#[test]
fn an_older_version_is_picked_if_the_newest_does_not_fit() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("shared", "1")])
        .add("a", "1.1.0", &[("shared", "2")])
        .add("a", "1.2.0", &[("missing", "1")])
        .add("b", "1.0.0", &[("shared", "1")])
        .add("shared", "1.0.0", &[])
        .add("shared", "2.0.0", &[]);
    assert_eq!(
        mods.resolve(&[("a", "1"), ("b", "1")]).unwrap(),
        ["a 1.0.0", "b 1.0.0", "shared 1.0.0"]
    );
}

#[test]
fn versions_that_the_project_cannot_use_are_passed_over() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[])
        .add_unusable("a", "1.1.0");
    assert_eq!(mods.resolve(&[("a", "1")]).unwrap(), ["a 1.0.0"]);
    let mods = Mods::default().add_unusable("a", "1.1.0");
    assert!(!Resolver::new(&mods).has("a", &VersionReq::STAR).unwrap());
}

#[test]
fn mods_can_depend_on_each_other() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("b", "1"), ("a", "1")])
        .add("b", "1.0.0", &[("a", "1")]);
    assert_eq!(mods.resolve(&[("a", "1")]).unwrap(), ["a 1.0.0", "b 1.0.0"]);
    let mods = Mods::default()
        .add("a", "2.0.0", &[("a", "1")])
        .add("a", "1.0.0", &[]);
    assert_eq!(mods.resolve(&[("a", "*")]).unwrap(), ["a 1.0.0"]);
}

#[test]
fn errors_name_all_that_do_not_agree() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("shared", "1")])
        .add("b", "1.0.0", &[("shared", "2")])
        .add("shared", "1.0.0", &[])
        .add("shared", "2.0.0", &[]);
    let error = mods.resolve(&[("a", "1"), ("b", "1")]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "no version of mod `shared` meets what is required: `^1` by `a` 1.0.0, `^2` by `b` 1.0.0"
    );

    // Not the first thing that did not fit, but the one that cannot be avoided.
    let mods = Mods::default()
        .add("a", "1.0.0", &[])
        .add("a", "1.1.0", &[("missing", "1")]);
    let error = mods.resolve(&[("a", "1"), ("gone", "1")]).unwrap_err();
    assert!(matches!(&error, Error::Unmet { name, .. } if name == "gone"));
}

#[test]
fn fixed_mods_have_one_version() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("own", "1")])
        .add("a", "1.1.0", &[("own", "2")])
        .add("own", "3.0.0", &[]);
    // It is never looked for elsewhere, and not in the answer.
    let resolve = |version: &str, needs: &[_]| {
        let own = Fixed {
            name: "own".to_owned(),
            version: version.parse().unwrap(),
            dependencies: dependencies(needs),
        };
        mods.resolve_with(&[own], &[("a", "1")])
    };
    assert_eq!(resolve("1.0.0", &[]).unwrap(), ["a 1.0.0"]);
    assert_eq!(resolve("2.0.0", &[("a", "1.1")]).unwrap(), ["a 1.1.0"]);
    let error = resolve("3.0.0", &[]).unwrap_err().to_string();
    assert_eq!(
        error,
        "mod `own` is 3.0.0, but required are `^2` by `a` 1.1.0"
    );
    let error = resolve("1.0.0", &[("own", "2")]).unwrap_err().to_string();
    assert!(error.contains("`own` is 1.0.0"), "{error}");
}

#[test]
fn the_source_is_asked_once_for_what_is_needed() {
    let mods = Mods::default()
        .add("a", "1.0.0", &[("b", "1")])
        .add("b", "1.0.0", &[])
        .add("c", "1.0.0", &[]);
    let mut resolver = Resolver::new(&mods);
    let any = VersionReq::STAR;
    assert!(resolver.has("a", &any).unwrap());
    let required = [("a".to_owned(), any)];
    resolver.resolve(&[], &required).unwrap();
    resolver.resolve(&[], &required).unwrap();
    assert_eq!(*mods.asked.borrow(), ["a", "b"]);

    let error = mods.resolve(&[("broken", "1")]).unwrap_err();
    assert_eq!(error.to_string(), "mod `broken`: no answer");
}

#[test]
fn what_does_not_matter_is_not_tried_again() {
    // Without conflict sets, each of the 30 mods would be tried at both versions: 2^30.
    let mut mods = Mods::default().add("z", "1.0.0", &[("missing", "1")]);
    let names: Vec<String> = (0..30).map(|i| format!("m{i}")).collect();
    for name in &names {
        mods = mods.add(name, "1.0.0", &[]).add(name, "1.1.0", &[]);
    }
    let mut required: Vec<_> = names.iter().map(|name| (name.as_str(), "1")).collect();
    required.push(("z", "1"));
    let error = mods.resolve(&required).unwrap_err();
    assert!(matches!(&error, Error::Unmet { name, .. } if name == "missing"));
}

/// Compared with trying every way to pick versions of a few mods: an answer is found exactly if there is
/// one.
#[test]
fn finds_an_answer_whenever_there_is_one() {
    const NAMES: [&str; 5] = ["a", "b", "c", "d", "e"];
    // The same numbers each time.
    let mut state = 1u64;
    let mut random = |below: u64| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) % below
    };
    let (mut solved, mut unsolved) = (0, 0);
    for _ in 0..1000 {
        let mut mods = Mods::default();
        for name in NAMES {
            for major in 1..=3 {
                let mut needs = Vec::new();
                for other in NAMES.into_iter().filter(|other| *other != name) {
                    if random(100) < 45 {
                        needs.push((other, ["1", "2", "3"][random(3) as usize]));
                    }
                }
                mods = mods.add(name, &format!("{major}.0.0"), &needs);
            }
        }
        // The major version of each mod, 0 being without it.
        let fits = |picks: &[u64; 5]| {
            let is_met = |(name, major): (&&str, &u64)| {
                let picked = mods.versions[*name].iter().find(|v| v.0.major == *major);
                picked.is_none_or(|(_, needs)| {
                    needs.iter().flatten().all(|(needed, requirement)| {
                        let at = NAMES.iter().position(|name| name == needed).unwrap();
                        requirement.matches(&Version::new(picks[at], 0, 0))
                    })
                })
            };
            picks[0] != 0 && picks[1] != 0 && NAMES.iter().zip(picks).all(is_met)
        };
        let has_answer = (0..4u64.pow(5))
            .map(|n| [n % 4, n / 4 % 4, n / 16 % 4, n / 64 % 4, n / 256])
            .any(|picks| fits(&picks));
        match mods.resolve(&[("a", "*"), ("b", "*")]) {
            Ok(picked) => {
                let mut picks = [0; 5];
                for pick in picked {
                    let (name, version) = pick.split_once(' ').unwrap();
                    let at = NAMES.iter().position(|n| *n == name).unwrap();
                    picks[at] = version.parse::<Version>().unwrap().major;
                }
                assert!(fits(&picks), "{picks:?}");
                solved += 1;
            }
            Err(Error::Unmet { .. }) => {
                assert!(!has_answer);
                unsolved += 1;
            }
            Err(e) => panic!("{e}"),
        }
    }
    assert!(solved > 100 && unsolved > 100, "{solved} {unsolved}");
}
