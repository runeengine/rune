//! Mods that `cargo xtask-web` measures and tests, one for each feature.

use rune_mod::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Debug;
use std::io::{IsTerminal, Write};
use std::net::{TcpStream, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A component only mods know.
#[derive(Serialize)]
struct Marker;

impl Component for Marker {
    const NAME: &'static str = "bench::Marker";
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct State(u32);

impl Component for State {
    const NAME: &'static str = "bench::State";
}

/// That of Bevy, which is the same as `rmod:transform`.
#[derive(Deserialize)]
struct BevyTransform {
    translation: [f32; 3],
}

impl Component for BevyTransform {
    const NAME: &'static str = "rune:bevy/bevy_transform::components::transform::Transform";
}

const ENTITIES: usize = 200;
const STEPS: u32 = 1_000_000;

rune_mod::export!(setup);

fn setup(app: &mut App) {
    if cfg!(feature = "interface") {
        return setup_interface(app);
    }
    app.add_systems(Schedule::Startup, spawn);
    if cfg!(feature = "entities") {
        app.add_systems(Schedule::Update, move_all);
    } else {
        app.add_systems(Schedule::Update, idle);
    }
}

fn spawn(commands: Commands) {
    if cfg!(feature = "std") {
        return use_std();
    }
    println!("Hello from bench!");
    for _ in 0..ENTITIES {
        commands.spawn((Transform::default(), Marker));
    }
}

fn idle() {
    if cfg!(feature = "compute") {
        std::hint::black_box(compute(STEPS));
    }
}

fn move_all(query: Query<Mut<Transform>, With<Marker>>) {
    for mut transform in query {
        transform.position[0] += 1.0;
    }
}

/// Uses what the others do not: the rest of the interface.
fn setup_interface(app: &mut App) {
    // Each finds what the one before it did, so it also says whether they run in order.
    app.add_systems(Schedule::Startup, prepare);
    app.add_systems(Schedule::Update, (change, check).chain());
}

fn prepare(commands: Commands) {
    let kept = commands.spawn_empty();
    kept.insert(State(1));
    let position = [1.0, 2.0, 3.0];
    commands
        .entity(&kept.id())
        .insert((Marker, Transform::from_position(position)));
    commands.spawn(State(10)).despawn();
    commands.spawn(State(20)).try_despawn();
}

fn change(query: Query<(Entity, Mut<State>, Mut<Transform>), With<Marker>>, commands: Commands) {
    for (entity, mut state, mut transform) in query {
        assert_eq!(*state, State(1));
        *state = State(2);
        transform.position[0] += 1.0;
        commands.entity(&entity).remove::<Marker>();
        println!("interface: changed");
    }
}

fn check(
    commands: Commands,
    query: Query<(Entity, Ref<State>, Ref<BevyTransform>), Without<Marker>>,
) {
    for (entity, state, transform) in query {
        assert_eq!(transform.translation, [2.0, 2.0, 3.0]);
        println!("interface: found {}", state.0);
        commands.entity(&entity).despawn();
    }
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
