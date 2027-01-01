//! Mod of `hello_web`: shows the texts that the project places in `scenes/main.toml` and turns them
//! as time passes, as they and `config/spinner.toml` say.

use rune_mod::prelude::*;
use serde::{Deserialize, Serialize};
use std::f64::consts::TAU;

/// What is in the config, by `config.schema.json`. What the project leaves out is as here.
#[derive(Deserialize)]
#[serde(default)]
struct Settings {
    /// Radians a text turns every second if it says nothing else.
    speed: f32,
    /// Path of an asset.
    image: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            speed: 1.0,
            image: None,
        }
    }
}

/// The component that the project gives entities, by `text.schema.json`.
#[derive(Serialize, Deserialize)]
struct Text {
    text: Option<String>,
    speed: Option<f32>,
}

impl Component for Text {
    const NAME: &'static str = "rmod:component/spinner/text";
}

/// The signal that a text gives when it has turned once around.
#[derive(Serialize)]
struct Turned {}

impl Event for Turned {
    const NAME: &'static str = "rmod:signal/spinner/text/turned";
}

/// The action that turns a text the other way from now on.
#[derive(Deserialize)]
struct Reverse {}

impl Event for Reverse {
    const NAME: &'static str = "rmod:action/spinner/text/reverse";
}

/// Bevy's. What is left out is as Bevy has it by default.
#[derive(Serialize)]
struct Sprite {
    image: Asset,
}

/// How Bevy writes an asset.
#[derive(Serialize)]
enum Asset {
    Path(String),
}

impl Component for Sprite {
    const NAME: &'static str = "rune:bevy/bevy_sprite::sprite::Sprite";
}

/// Bevy's.
#[derive(Serialize)]
struct Text2d(String);

impl Component for Text2d {
    const NAME: &'static str = "rune:bevy/bevy_sprite::text2d::Text2d";
}

rune_mod::export!(setup);

fn setup(app: &mut App) {
    app.add_systems(Schedule::Startup, spawn);
    // Not only at the start, so that entities can come later.
    app.add_systems(Schedule::Update, (show, reverse, spin));
}

fn spawn(commands: Commands, settings: Config<Settings>) {
    println!("Hello from spinner! It turns by {}", settings.speed);
    if let Some(image) = settings.into_inner().image {
        let image = Asset::Path(image);
        // It starts loading here.
        commands.spawn((
            Sprite { image },
            Transform::from_position([0.0, 210.0, 0.0]),
        ));
    }
}

fn show(commands: Commands, texts: Query<(Entity, Ref<Text>), Without<Text2d>>) {
    for (entity, text) in texts {
        let text = text.into_inner().text;
        let text = text.unwrap_or_else(|| "Hello from a mod".to_owned());
        println!("Hello from spinner! It shows: {text}");
        // Bevy gives it a `Transform` too, if the project did not.
        commands.entity(&entity).insert(Text2d(text));
    }
}

/// Does what the project joined to this, for the texts that it is for.
fn reverse(reverse: EventReader<Reverse>, texts: Query<Mut<Text>>, settings: Config<Settings>) {
    for (entity, Reverse {}) in reverse.read() {
        if let Some(mut text) = entity.and_then(|entity| texts.get(&entity)) {
            text.speed = Some(-text.speed.unwrap_or(settings.speed));
            println!("Hello from spinner! A text turns the other way");
        }
    }
}

fn spin(
    texts: Query<(Entity, Mut<Transform>, Ref<Text>)>,
    settings: Config<Settings>,
    time: Res<Time>,
    turned: EventWriter<Turned>,
) {
    for (entity, mut transform, text) in texts {
        let speed = text.speed.unwrap_or(settings.speed);
        transform.rotate_z(speed * time.delta);
        let turns = |seconds: f64| (f64::from(speed) * seconds / TAU).floor();
        if turns(time.elapsed) != turns(time.elapsed - f64::from(time.delta)) {
            turned.write_about(&entity, Turned {});
        }
    }
}
