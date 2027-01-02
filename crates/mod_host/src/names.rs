//! What the names that mods use stand for, and the values that the interface itself describes.

use anyhow::{Result, anyhow, bail};
use bevy::math::{Quat, Vec3};
use bevy::prelude::{AppTypeRegistry, Time, Transform};
use serde::{Deserialize, Serialize};

const TRANSFORM: &str = "rmod:transform";
const TIME: &str = "rmod:time";
/// Before the name of a mod and its component.
const COMPONENT: &str = "rmod:component/";
/// Before the name of a mod and its resource.
const RESOURCE: &str = "rmod:resource/";
/// Before the name of a mod and its event.
const EVENT: &str = "rmod:event/";
/// Before the name of a mod, its component and a signal of that. An event about the entity that gives it.
const SIGNAL: &str = "rmod:signal/";
/// Before the name of a mod, its component and an action of that. An event about the entity that is to do it. Without a
/// component, it is an action of the mod itself.
const ACTION: &str = "rmod:action/";
/// Before what only Rune has.
const OF_RUNE: &str = "rune:";
/// Before the path of a type.
const OF_BEVY: &str = "rune:bevy/";

/// A component, as a mod names it.
#[derive(Debug, PartialEq)]
pub enum Named {
    /// `rmod:transform`, for which JSON is a [`TransformValue`].
    Transform,
    /// The path of a type of Bevy, or else the name of one that only mods know.
    Path(String),
}

impl Named {
    pub fn parse(name: String, types: &AppTypeRegistry) -> Result<Self> {
        if name == TRANSFORM {
            return Ok(Self::Transform);
        }
        if let Some(path) = of_bevy(&name, types)? {
            return Ok(Self::Path(path.to_owned()));
        }
        if !name.starts_with(COMPONENT) && is_kept_free(&name) {
            bail!("this runtime has no component `{name}`");
        }
        Ok(Self::Path(name))
    }
}

/// A resource, as a mod names it.
#[derive(Debug, PartialEq)]
pub enum NamedResource {
    /// `rmod:time`, for which JSON is a [`TimeValue`].
    Time,
    /// One that only mods know, by its name.
    OfMods(String),
    /// A type of Bevy, by its path.
    OfBevy(String),
}

impl NamedResource {
    pub fn parse(name: String, types: &AppTypeRegistry) -> Result<Self> {
        if name == TIME {
            return Ok(Self::Time);
        }
        if let Some(path) = of_bevy(&name, types)? {
            return Ok(Self::OfBevy(path.to_owned()));
        }
        if !name.starts_with(RESOURCE) && is_kept_free(&name) {
            bail!("this runtime has no resource `{name}`");
        }
        Ok(Self::OfMods(name))
    }
}

/// `name`, if it can be that of an event.
pub fn event_name<'a>(name: &'a str, types: &AppTypeRegistry) -> Result<&'a str> {
    if of_bevy(name, types)?.is_some() {
        bail!("mods cannot use events of Bevy, such as `{name}`");
    }
    let of_mods = [EVENT, SIGNAL, ACTION];
    if !of_mods.iter().any(|kind| name.starts_with(kind)) && is_kept_free(name) {
        bail!("this runtime has no event `{name}`");
    }
    Ok(name)
}

/// The path of the type of Bevy or Rune that `name` is, if it is one.
fn of_bevy<'a>(name: &'a str, types: &AppTypeRegistry) -> Result<Option<&'a str>> {
    let is_type = |path: &str| types.read().get_with_type_path(path).is_some();
    match name.strip_prefix(OF_BEVY) {
        Some(path) if is_type(path) => Ok(Some(path)),
        Some(path) => bail!("there is no `{path}` of Bevy in this runtime"),
        // Those of Rune are called as mods do, such as `rune:scene`.
        None if name.starts_with(OF_RUNE) && is_type(name) => Ok(Some(name)),
        None if is_type(name) => {
            bail!("`{name}` is a type of Bevy, which mods call `{OF_BEVY}{name}`")
        }
        None => Ok(None),
    }
}

/// Whether mods cannot give this name to something, so that there can be more like `rmod:transform`.
fn is_kept_free(name: &str) -> bool {
    name.starts_with("rmod:") || name.starts_with("rune:")
}

/// What mods read and write of a [`Transform`]. All of it has to be there.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TransformValue {
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
}

pub fn transform_to_json(transform: &Transform) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&TransformValue {
        position: transform.translation.to_array(),
        rotation: transform.rotation.to_array(),
        scale: transform.scale.to_array(),
    })?)
}

pub fn transform_from_json(json: &[u8]) -> Result<Transform> {
    let value: TransformValue =
        serde_json::from_slice(json).map_err(|e| anyhow!("invalid `{TRANSFORM}`: {e}"))?;
    Ok(Transform {
        translation: Vec3::from_array(value.position),
        rotation: Quat::from_array(value.rotation),
        scale: Vec3::from_array(value.scale),
    })
}

/// What mods read of a [`Time`]: seconds.
#[derive(Serialize)]
struct TimeValue {
    delta: f64,
    elapsed: f64,
}

pub fn time_to_json(time: &Time) -> Result<Vec<u8>> {
    Ok(serde_json::to_vec(&TimeValue {
        delta: time.delta_secs_f64(),
        elapsed: time.elapsed_secs_f64(),
    })?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::reflect::TypePath;

    fn parse(name: &str) -> Result<Named> {
        let types = AppTypeRegistry::default();
        types.write().register::<Transform>();
        Named::parse(name.to_owned(), &types)
    }

    #[test]
    fn names_say_whose_they_are() {
        let path = |path: &str| Named::Path(path.to_owned());
        let bevy = Transform::type_path();
        assert_eq!(parse("rmod:transform").unwrap(), Named::Transform);
        assert_eq!(parse(&format!("rune:bevy/{bevy}")).unwrap(), path(bevy));
        let of_mod = "rmod:component/@alice/a/enemy";
        assert_eq!(parse(of_mod).unwrap(), path(of_mod));
        assert_eq!(parse("marker").unwrap(), path("marker"));
    }

    /// Else a mistake would be a component that nothing has.
    #[test]
    fn names_that_nobody_has_are_refused() {
        for name in [
            "rmod:transfrom",
            "rune:component/a/b",
            "rune:bevy/bevy_sprite::Sprit",
        ] {
            assert!(parse(name).is_err(), "{name}");
        }
        let error = parse(Transform::type_path()).unwrap_err().to_string();
        assert!(error.contains("rune:bevy/bevy_transform::"), "{error}");
    }

    #[test]
    fn rune_has_components_too() {
        #[derive(bevy::prelude::Component, bevy::reflect::Reflect)]
        #[reflect(type_path = false)]
        struct Own;
        impl TypePath for Own {
            fn type_path() -> &'static str {
                "rune:own"
            }
            fn short_type_path() -> &'static str {
                Self::type_path()
            }
        }

        let types = AppTypeRegistry::default();
        let parse = || Named::parse("rune:own".to_owned(), &types);
        assert!(parse().is_err());
        types.write().register::<Own>();
        assert_eq!(parse().unwrap(), Named::Path("rune:own".to_owned()));
    }

    #[test]
    fn resources_have_names_of_their_own() {
        let parse = |name: &str| NamedResource::parse(name.to_owned(), &AppTypeRegistry::default());
        let of_mods = |name: &str| NamedResource::OfMods(name.to_owned());
        assert_eq!(parse("rmod:time").unwrap(), NamedResource::Time);
        for name in ["rmod:resource/@alice/a/score", "score"] {
            assert_eq!(parse(name).unwrap(), of_mods(name));
        }
        for name in ["rmod:transform", "rmod:component/a/b", "rmod:tiem"] {
            assert!(parse(name).is_err(), "{name}");
        }
        assert!(super::tests::parse("rmod:resource/a/b").is_err());
    }

    #[test]
    fn events_have_names_of_their_own() {
        let types = AppTypeRegistry::default();
        types.write().register::<Transform>();
        for name in [
            "rmod:event/@alice/a/hit",
            "rmod:signal/@alice/a/button/pressed",
            "rmod:action/@alice/a/door/open",
            "hit",
        ] {
            assert_eq!(event_name(name, &types).unwrap(), name);
        }
        let of_bevy = "rune:bevy/bevy_transform::components::transform::Transform";
        for name in ["rmod:time", "rmod:resource/a/b", "rune:event", of_bevy] {
            assert!(event_name(name, &types).is_err(), "{name}");
        }
    }

    #[test]
    fn time_is_in_seconds() {
        let mut time = Time::<()>::default();
        time.advance_by(std::time::Duration::from_millis(1500));
        time.advance_by(std::time::Duration::from_millis(250));
        assert_eq!(
            time_to_json(&time).unwrap(),
            br#"{"delta":0.25,"elapsed":1.75}"#
        );
    }

    #[test]
    fn a_transform_is_the_same_after_json() {
        let transform = Transform::from_xyz(1.0, 2.5, -3.0)
            .with_rotation(Quat::from_rotation_z(1.0))
            .with_scale(Vec3::new(1.0, 2.0, 3.0));
        let json = transform_to_json(&transform).unwrap();
        assert_eq!(transform_from_json(&json).unwrap(), transform);
        for json in [
            r#"{ "position": [0, 0, 0] }"#,
            r#"{ "translation": [0, 0, 0], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1] }"#,
        ] {
            assert!(transform_from_json(json.as_bytes()).is_err(), "{json}");
        }
    }
}
