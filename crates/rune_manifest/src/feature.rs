//! What mods require of Rune: `requires` in `[runtime.rune]` of `rmod.toml` (see `docs/design/mod-requires.md`).

use crate::RUNTIME_NAME;
use rmod::RuntimeTables;
use rpak_manifest::Scene;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Something of the runtime that a mod can require. The crates `runeengine` and `bevy_rune` have a Cargo feature of
/// the same name for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    /// What drawing in 2D and 3D share. It does not say that there is a window.
    Render,
    /// Sprites, text and the 2D camera.
    Render2d,
    /// Meshes, lights and the 3D camera.
    Render3d,
    Window,
    /// Keyboard, mouse, touch and gamepads.
    Input,
    Audio,
    /// Bevy's UI.
    Ui,
}

impl Feature {
    pub const ALL: [Self; 7] = [
        Self::Render,
        Self::Render2d,
        Self::Render3d,
        Self::Window,
        Self::Input,
        Self::Audio,
        Self::Ui,
    ];

    /// What mods call it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Render => "render",
            Self::Render2d => "render2d",
            Self::Render3d => "render3d",
            Self::Window => "window",
            Self::Input => "input",
            Self::Audio => "audio",
            Self::Ui => "ui",
        }
    }

    /// The feature called `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|feature| feature.name() == name)
    }

    /// The one that comes with it, if any, which may bring another.
    const fn includes(self) -> Option<Self> {
        match self {
            Self::Render2d | Self::Render3d => Some(Self::Render),
            Self::Ui => Some(Self::Render2d),
            Self::Render | Self::Window | Self::Input | Self::Audio => None,
        }
    }
}

/// Some [`Feature`]s, always with all that they include.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Features(BTreeSet<Feature>);

impl Features {
    pub fn contains(&self, feature: Feature) -> bool {
        self.0.contains(&feature)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each once, in the order of [`Feature::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = Feature> {
        self.0.iter().copied()
    }

    /// Adds all of `other`, such as those of another mod of a project.
    pub fn add(&mut self, other: &Self) {
        self.0.extend(&other.0);
    }
}

impl FromIterator<Feature> for Features {
    fn from_iter<I: IntoIterator<Item = Feature>>(features: I) -> Self {
        let with_included =
            |feature| std::iter::successors(Some(feature), |feature: &Feature| feature.includes());
        Self(features.into_iter().flat_map(with_included).collect())
    }
}

/// The names, as in `render, render2d`, or `none`.
impl fmt::Display for Features {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("none");
        }
        let names: Vec<_> = self.iter().map(Feature::name).collect();
        f.write_str(&names.join(", "))
    }
}

/// What a mod requires, by the tables `runtime` of its manifest: `None` if it does not say. The mods it depends on
/// say it themselves.
///
/// Fails if `requires` is not a list of names that are known.
pub fn required_features(runtime: &RuntimeTables) -> Result<Option<Features>, String> {
    let Some(requires) = runtime
        .get(RUNTIME_NAME)
        .and_then(|table| table.get("requires"))
    else {
        return Ok(None);
    };
    let of_table = |message| format!("`requires` in [runtime.{RUNTIME_NAME}] {message}");
    let not_a_list = || of_table("must be a list of names, as in [\"render2d\"]".to_owned());
    let feature = |name: &serde_json::Value| {
        let name = name.as_str().ok_or_else(not_a_list)?;
        Feature::from_name(name).ok_or_else(|| {
            let known = Feature::ALL.map(Feature::name).join("`, `");
            of_table(format!(
                "has {name:?}, which is not known; there is `{known}`"
            ))
        })
    };
    let names = requires.as_array().ok_or_else(not_a_list)?;
    names
        .iter()
        .map(feature)
        .collect::<Result<_, _>>()
        .map(Some)
}

/// Checks what the tables `runtime` of a mod's manifest say to Rune, before it is published for good: that there is
/// nothing but `requires`, as a misspelled key would say nothing, and [what that has](required_features).
pub fn check_runtime_table(runtime: &RuntimeTables) -> Result<(), String> {
    let mut keys = runtime.get(RUNTIME_NAME).into_iter().flatten();
    if let Some((key, _)) = keys.find(|(key, _)| *key != "requires") {
        return Err(format!(
            "[runtime.{RUNTIME_NAME}] has the key {key:?}, which is not known; there is `requires`"
        ));
    }
    required_features(runtime).map(drop)
}

/// How the paths of Bevy's types begin that are only of use with a feature. Mods name components by them. For Bevy
/// 0.20: to be looked through with each new version.
const TYPE_PATHS: [(&str, Feature); 22] = [
    ("bevy_render::", Feature::Render),
    ("bevy_core_pipeline::", Feature::Render),
    ("bevy_camera::", Feature::Render),
    ("bevy_mesh::", Feature::Render),
    ("bevy_post_process::", Feature::Render),
    ("bevy_anti_alias::", Feature::Render),
    ("bevy_sprite::", Feature::Render2d),
    ("bevy_sprite_render::", Feature::Render2d),
    ("bevy_text::", Feature::Render2d),
    ("bevy_camera::components::Camera2d", Feature::Render2d),
    ("bevy_mesh::components::Mesh2d", Feature::Render2d),
    ("bevy_pbr::", Feature::Render3d),
    ("bevy_light::", Feature::Render3d),
    ("bevy_gltf::", Feature::Render3d),
    ("bevy_camera::components::Camera3d", Feature::Render3d),
    ("bevy_mesh::components::Mesh3d", Feature::Render3d),
    ("bevy_window::", Feature::Window),
    ("bevy_input::", Feature::Input),
    ("bevy_audio::", Feature::Audio),
    ("bevy_ui::", Feature::Ui),
    ("bevy_ui_render::", Feature::Ui),
    ("bevy_ui_widgets::", Feature::Ui),
];

/// What `component`, the WebAssembly of a mod, looks like it requires, but `declared` does not have, each with how
/// the name in it begins that it is guessed from. One that comes with another of them is left out.
///
/// It can be wrong both ways: a name can be there for something that the mod can do without, and a mod can put names
/// together only as it runs.
pub fn undeclared_features(
    component: &[u8],
    declared: &Features,
) -> BTreeMap<Feature, &'static str> {
    let mut found = BTreeMap::new();
    // Strings are next to each other with nothing between, so where a name begins or ends is not known.
    for (at, _) in component
        .windows(5)
        .enumerate()
        .filter(|(_, bytes)| bytes == b"bevy_")
    {
        for (path, feature) in TYPE_PATHS {
            if !declared.contains(feature) && component[at..].starts_with(path.as_bytes()) {
                found.entry(feature).or_insert(path);
            }
        }
    }
    let included: Vec<_> = found
        .keys()
        .filter_map(|feature| feature.includes())
        .flat_map(|feature| Features::from_iter([feature]).0)
        .collect();
    found.retain(|feature, _| !included.contains(feature));
    found
}

/// What the components of Rune in `scene` require. Those of mods are up to the mods.
pub fn scene_features(scene: &Scene) -> Features {
    let entities = scene.entities.iter();
    entities
        .filter_map(|entity| entity.runtimes.get(RUNTIME_NAME))
        .flat_map(|components| components.keys())
        .filter(|name| matches!(name.as_str(), "camera" | "sprite"))
        .map(|_| Feature::Render2d)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn required(table: &str) -> Result<Option<String>, String> {
        let manifest = format!(
            "[mod]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"a.wasm\"\n[runtime.other]\nrequires = 1\n{table}"
        );
        let manifest: rmod::Manifest = manifest.parse().unwrap();
        let features = required_features(&manifest.runtime)?;
        Ok(features.map(|features| features.to_string()))
    }

    #[test]
    fn what_is_included_comes_along() {
        for (requires, expected) in [
            ("[]", "none"),
            ("['render2d']", "render, render2d"),
            ("['render2d', 'render', 'render2d']", "render, render2d"),
            ("['ui']", "render, render2d, ui"),
            ("['window', 'render3d']", "render, render3d, window"),
            ("['input', 'audio']", "input, audio"),
        ] {
            let table = format!("[runtime.rune]\nrequires = {requires}");
            assert_eq!(required(&table).unwrap().unwrap(), expected, "{requires}");
        }
    }

    #[test]
    fn a_mod_need_not_say() {
        assert_eq!(required(""), Ok(None));
        assert_eq!(required("[runtime.rune]"), Ok(None));
    }

    #[test]
    fn mods_with_other_keys_are_not_published() {
        let check = |table: &str| {
            let manifest =
                format!("[mod]\nname = \"a\"\nversion = \"0.1.0\"\nentry = \"a.wasm\"\n{table}");
            let manifest: rmod::Manifest = manifest.parse().unwrap();
            check_runtime_table(&manifest.runtime)
        };
        for table in [
            "",
            "[runtime.rune]",
            "[runtime.rune]\nrequires = ['audio']",
            "[runtime.other]\nrequire = 1",
        ] {
            assert_eq!(check(table), Ok(()), "{table}");
        }
        for (table, expected) in [
            ("require = ['audio']", "has the key \"require\""),
            ("requires = ['audio']\na.b = 1", "has the key \"a\""),
            ("requires = ['sound']", "has \"sound\""),
        ] {
            let error = check(&format!("[runtime.rune]\n{table}")).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn what_looks_left_out_is_found() {
        let undeclared = |component: &str, declared: &[Feature]| {
            let declared = declared.iter().copied().collect();
            let found = undeclared_features(component.as_bytes(), &declared);
            let found: Vec<_> = found
                .iter()
                .map(|(feature, path)| format!("{} {path}", feature.name()))
                .collect();
            found.join(", ")
        };
        // As compilers write them: with nothing between.
        let spinner = "struct Textbevy_sprite::text2d::Text2da transform is\
                       bevy_transform::components::transform::Transform";
        for (component, declared, expected) in [
            (spinner, &[][..], "render2d bevy_sprite::"),
            (spinner, &[Feature::Render], "render2d bevy_sprite::"),
            (spinner, &[Feature::Render2d], ""),
            (spinner, &[Feature::Ui], ""),
            (
                "bevy_camera::visibility::Visibility",
                &[],
                "render bevy_camera::",
            ),
            (
                "bevy_camera::components::Camera2d",
                &[Feature::Render3d],
                "render2d bevy_camera::components::Camera2d",
            ),
            (
                "bevy_ui::ui_node::Nodebevy_sprite::sprite::Sprite",
                &[],
                "ui bevy_ui::",
            ),
            (
                "bevy_audio::audio::AudioPlayerbevy_mesh::components::Mesh3d",
                &[Feature::Window],
                "render3d bevy_mesh::components::Mesh3d, audio bevy_audio::",
            ),
            ("bevy_ecs::name::Name bevy_", &[], ""),
            ("", &[], ""),
        ] {
            assert_eq!(undeclared(component, declared), expected, "{component}");
        }
    }

    #[test]
    fn other_names_are_refused() {
        for (requires, expected) in [
            ("['render2D']", "has \"render2D\", which is not known"),
            ("['web']", "`ui`"),
            ("'render'", "must be a list"),
            ("[1]", "must be a list"),
        ] {
            let error = required(&format!("[runtime.rune]\nrequires = {requires}")).unwrap_err();
            assert!(error.contains(expected), "{requires}: {error}");
        }
    }

    #[test]
    fn scenes_require_what_draws_their_components() {
        let of = |toml: &str| scene_features(&Scene::parse(toml).unwrap()).to_string();
        assert_eq!(of("[[entity]]\nrune.camera = {}\n"), "render, render2d");
        assert_eq!(
            of("[[entity]]\nrune.transform = {}\nmods.a.sprite = {}\nother.camera = {}\n"),
            "none"
        );
    }

    #[test]
    fn the_crates_have_a_cargo_feature_for_each() {
        for name in ["rune", "bevy_rune"] {
            let path = format!("{}/../{name}/Cargo.toml", env!("CARGO_MANIFEST_DIR"));
            let text = std::fs::read_to_string(path).unwrap();
            let defaults = text.lines().find(|line| line.starts_with("default = ["));
            for feature in Feature::ALL.map(Feature::name) {
                assert!(defaults.unwrap().contains(&format!("\"{feature}\"")));
                let mut lines = text.lines();
                assert!(lines.any(|line| line.starts_with(&format!("{feature} = ["))));
            }
        }
    }
}
