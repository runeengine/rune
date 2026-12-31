//! Mod of `hello_web`: shows the texts that the project places in `scenes/main.toml` and turns them
//! every frame, as they and `config/spinner.toml` say.

use serde::Deserialize;
use serde_json::{Value, json};

wit_bindgen::generate!({
    path: "wit",
    world: "rune:spinner/spinner",
    generate_all,
});

use wasvy::ecs::app::{Component, QueryFor, Schedule, System};

const SPRITE: &str = "bevy_sprite::sprite::Sprite";
const TEXT_2D: &str = "bevy_sprite::text2d::Text2d";
const TRANSFORM: &str = "bevy_transform::components::transform::Transform";

/// The config that the project gives this mod, by its name in `rmod.toml`.
const CONFIG: &str = "rune:config/spinner";

/// The component that the project gives entities, by the name of this mod and its own in `rmod.toml`.
const TEXT: &str = "rune:component/spinner/text";

/// What is in the config, by `config.schema.json`. What the project leaves out is as here.
#[derive(Deserialize)]
#[serde(default)]
struct Config {
    /// Radians a text turns every frame if it says nothing else.
    speed: f64,
    /// Path of an asset.
    image: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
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

/// What is in [`TEXT`], by `text.schema.json`.
#[derive(Deserialize)]
struct Text {
    text: Option<String>,
    speed: Option<f64>,
}

impl Text {
    /// Reads what a query for [`TEXT`] gives.
    fn read(component: &Component) -> Self {
        serde_json::from_slice(&component.get()).expect("it was checked by the schema")
    }
}

struct Spinner;

fn component(path: &str, value: Value) -> (String, Vec<u8>) {
    (path.to_owned(), value.to_string().into_bytes())
}

impl Guest for Spinner {
    fn setup(app: App) {
        let spawn = System::new("spawn");
        spawn.add_commands();
        spawn.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);
        app.add_systems(&Schedule::ModStartup, &[&spawn]);

        // Not only at the start, so that entities can come later.
        let show = System::new("show");
        show.add_commands();
        show.add_query(&[
            QueryFor::Ref(TEXT.to_owned()),
            QueryFor::Without(TEXT_2D.to_owned()),
        ]);
        let spin = System::new("spin");
        spin.add_query(&[
            QueryFor::Mut(TRANSFORM.to_owned()),
            QueryFor::Ref(TEXT.to_owned()),
        ]);
        spin.add_query(&[QueryFor::Ref(CONFIG.to_owned())]);
        app.add_systems(&Schedule::Update, &[&show, &spin]);
    }

    fn spawn(commands: Commands, config: Query) {
        let config = Config::read(&config);
        println!("Hello from spinner! It turns by {}", config.speed);
        if let Some(image) = config.image {
            commands.spawn(&[
                // It starts loading here. What is left out is as Bevy has it by default.
                component(SPRITE, json!({ "image": { "Path": image } })),
                component(TRANSFORM, json!({ "translation": [0.0, 210.0, 0.0] })),
            ]);
        }
    }

    fn show(commands: Commands, texts: Query) {
        while let Some(result) = texts.iter() {
            let text = Text::read(&result.component(0)).text;
            let text = text.unwrap_or_else(|| "Hello from a mod".to_owned());
            println!("Hello from spinner! It shows: {text}");
            // Bevy gives it a `Transform` too, if the project did not.
            let entity = commands.entity(&result.entity());
            entity.insert(&[component(TEXT_2D, json!(text))]);
        }
    }

    fn spin(query: Query, config: Query) {
        let default = Config::read(&config).speed;
        while let Some(result) = query.iter() {
            let transform = result.component(0);
            let step = Text::read(&result.component(1)).speed.unwrap_or(default);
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
