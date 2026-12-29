//! Mods that `cargo xtask-web` measures and tests, one for each feature.

use serde_json::{Value, json};
use std::collections::HashMap;
use std::fmt::Debug;
use std::io::{IsTerminal, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

wit_bindgen::generate!({
    inline: "
        package rune:bench;

        world bench {
            use wasvy:ecs/app@0.0.11.{commands, query};
            export spawn: func(commands: commands);
            export idle: func(commands: commands);
            export move-all: func(query: query);
            export prepare: func(commands: commands);
            export change-ALL: func(query: query, commands: commands);
            export check: func(commands: commands, query: query);
            include wasvy:ecs/guest@0.0.11;
        }
    ",
    path: [
        "../../../../examples/projects/hello_web/mods/spinner/wit/deps/bevy-ecs.wit",
        "../../../../examples/projects/hello_web/mods/spinner/wit/deps/wasvy-ecs.wit",
    ],
    world: "rune:bench/bench",
    generate_all,
});

use wasvy::ecs::app::{QueryFor, Schedule, System};

/// A component only mods know.
const MARKER: &str = "bench::Marker";
const STATE: &str = "bench::State";
const TRANSFORM: &str = "bevy_transform::components::transform::Transform";
const ENTITIES: usize = 200;
const STEPS: u32 = 1_000_000;

struct Bench;

impl Guest for Bench {
    fn setup(app: App) {
        if cfg!(feature = "interface") {
            return setup_interface(app);
        }
        let spawn = System::new("spawn");
        spawn.add_commands();
        app.add_systems(&Schedule::ModStartup, &[&spawn]);

        if cfg!(feature = "entities") {
            let system = System::new("move-all");
            system.add_query(&[
                QueryFor::Mut(TRANSFORM.to_owned()),
                QueryFor::With(MARKER.to_owned()),
            ]);
            app.add_systems(&Schedule::Update, &[&system]);
        } else {
            let system = System::new("idle");
            system.add_commands();
            app.add_systems(&Schedule::Update, &[&system]);
        }
    }

    fn spawn(commands: Commands) {
        if cfg!(feature = "std") {
            return use_std();
        }
        println!("Hello from bench!");
        let transform = json!({
            "translation": [0.0, 0.0, 0.0],
            "rotation": [0.0, 0.0, 0.0, 1.0],
            "scale": [1.0, 1.0, 1.0],
        });
        for _ in 0..ENTITIES {
            commands.spawn(&[
                (TRANSFORM.to_owned(), transform.to_string().into_bytes()),
                (MARKER.to_owned(), b"null".to_vec()),
            ]);
        }
    }

    fn idle(_: Commands) {
        if cfg!(feature = "compute") {
            std::hint::black_box(compute(STEPS));
        }
    }

    fn prepare(commands: Commands) {
        let kept = commands.spawn_empty();
        kept.insert(&[state("1")]);
        commands
            .entity(&kept.id())
            .insert(&[(MARKER.to_owned(), b"null".to_vec())]);
        commands.spawn(&[state("10")]).despawn();
        commands.spawn(&[state("20")]).try_despawn();
    }

    fn change_all(query: Query, commands: Commands) {
        while let Some(result) = query.iter() {
            let component = result.component(0);
            assert_eq!(component.get(), b"1");
            component.set(b"2");
            assert_eq!(component.get(), b"2");
            commands
                .entity(&result.entity())
                .remove(&[MARKER.to_owned()]);
            println!("interface: changed");
        }
    }

    fn check(commands: Commands, query: Query) {
        while let Some(result) = query.iter() {
            let value = result.component(0).get();
            println!("interface: found {}", String::from_utf8_lossy(&value));
            commands.entity(&result.entity()).despawn();
        }
    }

    fn move_all(query: Query) {
        while let Some(result) = query.iter() {
            let transform = result.component(0);
            let mut value: Value =
                serde_json::from_slice(&transform.get()).expect("a transform is JSON");
            let x = value["translation"][0].as_f64().unwrap_or_default();
            value["translation"][0] = json!(x + 1.0);
            transform.set(&value.to_string().into_bytes());
        }
    }
}

/// Uses what the others do not: the rest of the interface, but for `invoke` and `serialize`.
fn setup_interface(app: App) {
    let prepare = System::new("prepare");
    prepare.add_commands();
    app.add_systems(&Schedule::ModStartup, &[&prepare]);

    // Names can have words in capitals, which jco itself fails on.
    let change = System::new("change-ALL");
    change.add_query(&[
        QueryFor::With(MARKER.to_owned()),
        QueryFor::Mut(STATE.to_owned()),
    ]);
    change.add_commands();
    let check = System::new("check");
    check.add_commands();
    check.add_query(&[
        QueryFor::Ref(STATE.to_owned()),
        QueryFor::Without(MARKER.to_owned()),
    ]);
    check.after(&change);
    app.add_systems(&Schedule::Update, &[&check, &change]);
}

/// Uses what the standard library needs WASI for, and says what it got.
fn use_std() {
    let says = |what: &str, value: &dyn Debug| println!("std: {what} {value:?}");
    print!("std: in ");
    std::io::stdout().flush().unwrap();
    println!("parts, \u{3042}");
    // Written in more than one part.
    let to = "stderr";
    eprintln!("std: to {to}");

    says("args", &std::env::args().count());
    says("vars", &std::env::vars().count());
    says(
        "stdin",
        &std::io::stdin().read_line(&mut String::new()).ok(),
    );
    says("terminal", &std::io::stdout().is_terminal());

    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    says("after 2026", &(since.as_secs() > 1_767_225_600));
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(20));
    let slept = start.elapsed().as_millis();
    says("slept", &(20..1000).contains(&slept));
    // Its hasher is seeded at random.
    says("map", &HashMap::from([(1, 2)])[&1]);

    says("read", &std::fs::read("/file").is_err());
    says("write", &std::fs::write("file", "data").is_err());
    says("list", &std::fs::read_dir("/").is_err());
    says("tcp", &TcpStream::connect("127.0.0.1:80").is_err());
    says("udp", &UdpSocket::bind("127.0.0.1:0").is_err());
    says("lookup", &("localhost", 80).to_socket_addrs().is_err());
    print!("std: exits");
    std::process::exit(3);
}

fn state(value: &str) -> (String, Vec<u8>) {
    (STATE.to_owned(), value.as_bytes().to_vec())
}

/// Reads and writes memory at random.
fn compute(steps: u32) -> u32 {
    let mut memory = vec![0u32; 1 << 14];
    let mut x = 1u32;
    for _ in 0..steps {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        let cell = &mut memory[(x >> 18) as usize];
        *cell = cell.wrapping_add(x);
        x ^= *cell & 1;
    }
    x
}

export!(Bench);
