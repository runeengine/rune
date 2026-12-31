//! Mod of `hello_web`: spawns text and turns it every frame, as the project's `config/spinner.toml`
//! says.

use serde::Deserialize;
use serde_json::{Value, json};

wit_bindgen::generate!({
    path: "wit",
    world: "rune:spinner/spinner",
    generate_all,
});

use wasvy::ecs::app::{QueryFor, Schedule, System};

const CAMERA: &str = "bevy_camera::components::Camera2d";
const SPRITE: &str = "bevy_sprite::sprite::Sprite";
const TEXT: &str = "bevy_sprite::text2d::Text2d";
const TRANSFORM: &str = "bevy_transform::components::transform::Transform";

/// The config that the project gives this mod, by its name in `rmod.toml`.
const CONFIG: &str = "rune:config/spinner";

/// What is in the config, by `config.schema.json`. What the project leaves out is as here.
#[derive(Deserialize)]
#[serde(default)]
struct Config {
    text: String,
    /// Radians the text turns every frame.
    speed: f64,
    /// Path of an asset.
    image: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            text: "Hello from a mod".to_owned(),
            speed: 0.02,
            image: None,
        }
    }
}

impl Config {
    /// Reads what a query for [`CONFIG`] gives.
    fn read(query: &Query) -> Self {
        let Some(result) = query.iter() else {
            return Self::default();
        };
        serde_json::from_slice(&result.component(0).get()).expect("it was checked by the schema")
    }
}

struct Spinner;

fn transform(translation: [f64; 3], scale: f64) -> Value {
    json!({
        "translation": translation,
        "rotation": [0.0, 0.0, 0.0, 1.0],
        "scale": [scale, scale, 1.0],
    })
}

fn component(path: &str, value: Value) -> (String, Vec<u8>) {
    (path.to_owned(), value.to_string().into_bytes())
}

impl Guest for Spinner {
    fn setup(app: App) {
        let spawn = System::new("spawn");
        spawn.add_commands();
        spawn.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);
        app.add_systems(&Schedule::ModStartup, &[&spawn]);

        let spin = System::new("spin");
        spin.add_query(&[
            QueryFor::Mut(TRANSFORM.to_owned()),
            QueryFor::With(TEXT.to_owned()),
        ]);
        spin.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);
        app.add_systems(&Schedule::Update, &[&spin]);
    }

    fn spawn(commands: Commands, config: Query) {
        let config = Config::read(&config);
        println!("Hello from spinner! It shows: {}", config.text);
        commands.spawn(&[component(CAMERA, json!({}))]);
        commands.spawn(&[
            component(TEXT, json!(config.text)),
            component(TRANSFORM, transform([0.0, 0.0, 0.0], 2.0)),
        ]);
        if let Some(image) = config.image {
            commands.spawn(&[
                // It starts loading here. What is left out is as Bevy has it by default.
                component(SPRITE, json!({ "image": { "Path": image } })),
                component(TRANSFORM, transform([0.0, 210.0, 0.0], 1.0)),
            ]);
        }
    }

    fn spin(query: Query, config: Query) {
        let step = Config::read(&config).speed;
        while let Some(result) = query.iter() {
            let transform = result.component(0);
            let mut value: Value =
                serde_json::from_slice(&transform.get()).expect("a transform is JSON");
            let part = |i: usize| value["rotation"][i].as_f64().unwrap_or_default();
            let angle = 2.0 * part(2).atan2(part(3)) + step;
            value["rotation"] = json!([0.0, 0.0, (angle / 2.0).sin(), (angle / 2.0).cos()]);
            transform.set(&value.to_string().into_bytes());
        }
    }
}

export!(Spinner);
