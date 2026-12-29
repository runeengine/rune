//! Mod of the web prototype's demo: spawns text and turns it every frame.

use serde_json::{Value, json};

wit_bindgen::generate!({
    path: "wit",
    world: "rune:spinner/spinner",
    generate_all,
});

use wasvy::ecs::app::{QueryFor, Schedule, System};

const CAMERA: &str = "bevy_camera::components::Camera2d";
const TEXT: &str = "bevy_sprite::text2d::Text2d";
const TRANSFORM: &str = "bevy_transform::components::transform::Transform";

/// Radians the text turns every frame.
const STEP: f64 = 0.02;

struct Spinner;

fn component(path: &str, value: Value) -> (String, Vec<u8>) {
    (path.to_owned(), value.to_string().into_bytes())
}

impl Guest for Spinner {
    fn setup(app: App) {
        let spawn = System::new("spawn");
        spawn.add_commands();
        app.add_systems(&Schedule::ModStartup, &[&spawn]);

        let spin = System::new("spin");
        spin.add_query(&[
            QueryFor::Mut(TRANSFORM.to_owned()),
            QueryFor::With(TEXT.to_owned()),
        ]);
        app.add_systems(&Schedule::Update, &[&spin]);
    }

    fn spawn(commands: Commands) {
        println!("Hello from spinner!");
        commands.spawn(&[component(CAMERA, json!({}))]);
        commands.spawn(&[
            component(TEXT, json!("Hello from a mod")),
            component(
                TRANSFORM,
                json!({
                    "translation": [0.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0, 1.0],
                    "scale": [2.0, 2.0, 1.0],
                }),
            ),
        ]);
    }

    fn spin(query: Query) {
        while let Some(result) = query.iter() {
            let transform = result.component(0);
            let mut value: Value =
                serde_json::from_slice(&transform.get()).expect("a transform is JSON");
            let part = |i: usize| value["rotation"][i].as_f64().unwrap_or_default();
            let angle = 2.0 * part(2).atan2(part(3)) + STEP;
            value["rotation"] = json!([0.0, 0.0, (angle / 2.0).sin(), (angle / 2.0).cos()]);
            transform.set(&value.to_string().into_bytes());
        }
    }
}

export!(Spinner);
