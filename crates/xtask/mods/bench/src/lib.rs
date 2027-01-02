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

/// A resource only mods know.
#[derive(Serialize, Deserialize)]
struct Count(u32);

impl Resource for Count {
    const NAME: &'static str = "rmod:resource/bench/count";
}

/// How much was hit, once [`step`] knows it.
#[derive(Serialize, Deserialize)]
struct Stepped(u32);

impl Resource for Stepped {
    const NAME: &'static str = "rmod:resource/bench/stepped";
}

#[derive(Serialize, Deserialize)]
struct Hit(u32);

impl Event for Hit {
    const NAME: &'static str = "rmod:event/bench/hit";
}

/// Nobody writes it.
#[derive(Serialize, Deserialize)]
struct Over;

impl Event for Over {
    const NAME: &'static str = "rmod:event/bench/over";
}

#[derive(Serialize, Deserialize)]
struct Hurt(u32);

impl Component for Hurt {
    const NAME: &'static str = "rmod:component/bench/hurt";
}

/// What was in a file, once [`load_file`] is done.
#[derive(Serialize, Deserialize)]
struct Read(String);

impl Resource for Read {
    const NAME: &'static str = "rmod:resource/bench/read";
}

/// Is only made once [`Count`] is gone.
#[derive(Serialize, Deserialize)]
struct Done;

impl Resource for Done {
    const NAME: &'static str = "rmod:resource/bench/done";
}

/// That of Bevy, which is the same as `rmod:time`.
#[derive(Deserialize)]
struct BevyTime {
    delta_secs: f32,
}

impl Resource for BevyTime {
    const NAME: &'static str = "rune:bevy/bevy_time::time::Time<()>";
}

/// That of Bevy by which the time can be made to run faster. Whatever is in it, all of it has to be written back.
#[derive(Serialize, Deserialize)]
struct VirtualTime(serde_json::Value);

impl Resource for VirtualTime {
    const NAME: &'static str = "rune:bevy/bevy_time::time::Time<bevy_time::virt::Virtual>";
}

const ENTITIES: usize = 200;
const STEPS: u32 = 1_000_000;

rune_mod::export!(setup);

fn setup(app: &mut App) {
    if cfg!(feature = "interface") {
        return setup_interface(app);
    }
    if cfg!(feature = "image") {
        app.add_systems(Schedule::Update, load_image);
        return;
    }
    if cfg!(feature = "scene") {
        app.add_systems(Schedule::Startup, show_scene);
        app.add_systems(Schedule::Update, (next_scene, say_placed).chain());
        return;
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
    app.add_systems(Schedule::Update, (change, check, hear, hurt).chain());
    app.add_systems(Schedule::FixedUpdate, step);
    app.add_systems(Schedule::Update, load_file);
    app.add_systems(Schedule::Update, (count, finish).chain());
    app.add_systems(Schedule::Update, never);
}

fn prepare(commands: Commands, count: Option<Res<Count>>, hits: EventWriter<Hit>) {
    // All systems of the mod are there already, and get these.
    hits.write(Hit(1));
    hits.write_about(&commands.spawn_empty().id(), Hit(2));

    assert!(count.is_none());
    commands.insert_resource(Count(10));
    commands.insert_resource(Count(0));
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

/// Runs in each frame, and would say more if it got an event twice.
fn hear(
    hits: EventReader<Hit>,
    over: EventReader<Over>,
    all: Query<Entity>,
    states: Query<Ref<State>>,
    commands: Commands,
) {
    for (entity, hit) in hits.read() {
        println!("interface: hit {}", hit.0);
        if let Some(entity) = entity {
            assert!(all.get(&entity).is_some());
            assert!(states.get(&entity).is_none());
            commands.entity(&entity).insert(Hurt(hit.0));
        }
    }
    assert_eq!(over.read().count(), 0);
}

fn hurt(hurt: Query<(Entity, Ref<Hurt>)>, commands: Commands) {
    for (entity, hurt) in hurt {
        println!("interface: hurt {}", hurt.0);
        commands.entity(&entity).despawn();
    }
}

/// There may be frames before this runs for the first time, and it still gets all.
fn step(hits: EventReader<Hit>, commands: Commands) {
    let sum: u32 = hits.read().map(|(_, hit)| hit.0).sum();
    if sum > 0 {
        commands.insert_resource(Stepped(sum));
    }
}

fn count(
    mut count: ResMut<Count>,
    mut speed: ResMut<VirtualTime>,
    time: Res<Time>,
    bevy: Res<BevyTime>,
    commands: Commands,
) {
    assert!((time.delta - bevy.delta_secs).abs() < 1e-6);
    count.0 += 1;
    match count.0 {
        1 => speed.0["context"]["relative_speed"] = 2.0.into(),
        // Bevy has used it since.
        2 => assert_eq!(speed.0["context"]["effective_speed"], 2.0),
        _ => {
            assert!(time.elapsed > 0.0);
            println!("interface: counted {}", count.0);
            commands.remove_resource::<Count>();
        }
    }
}

fn finish(
    count: Option<Res<Count>>,
    done: Option<Res<Done>>,
    stepped: Res<Stepped>,
    read: Res<Read>,
    commands: Commands,
) {
    if count.is_none() && done.is_none() {
        assert_eq!(stepped.0, 3);
        assert_eq!(read.0, "Hello from a file");
        println!("interface: removed");
        commands.insert_resource(Done);
    }
}

/// A file of the project, over several frames.
fn load_file(read: Option<Res<Read>>, commands: Commands) {
    if read.is_some() {
        return;
    }
    const PATH: &str = "data/hello.txt";
    match assets::load(PATH, assets::Kind::File) {
        assets::State::Loading => assert_eq!(assets::read(PATH), None),
        assets::State::Loaded => {
            let text = String::from_utf8(assets::read(PATH).unwrap()).unwrap();
            commands.insert_resource(Read(text));
            assets::unload(PATH, assets::Kind::File);
            assert_eq!(assets::read(PATH), None);
            let outside = assets::load("../rune.toml", assets::Kind::File);
            assert!(matches!(outside, assets::State::Failed(_)));
        }
        assets::State::Failed(error) => panic!("{error}"),
    }
}

/// Says each state once.
fn load_image(said: Option<Res<Read>>, commands: Commands) {
    let state = match assets::load("mark.png", assets::Kind::Image) {
        assets::State::Loading => "loading",
        assets::State::Loaded => "loaded",
        assets::State::Failed(_) => "failed",
    };
    if said.is_none_or(|said| said.0 != state) {
        println!("image: {state}");
        commands.insert_resource(Read(state.to_owned()));
    }
}

/// What is in a scene of the project.
#[derive(Serialize, Deserialize)]
struct Scene {
    name: String,
}

impl Component for Scene {
    const NAME: &'static str = "rune:scene";
}

/// What the scenes place.
#[derive(Serialize, Deserialize)]
struct Placed(String);

impl Component for Placed {
    const NAME: &'static str = "rmod:component/bench/placed";
}

fn show_scene(commands: Commands) {
    let name = "one".to_owned();
    commands.spawn(Scene { name });
}

/// The signal of what a scene places, that it is there.
#[derive(Serialize)]
struct Shown {}

impl Event for Shown {
    const NAME: &'static str = "rmod:signal/bench/placed/shown";
}

/// The action of this mod, to go from the first scene to the second.
#[derive(Deserialize)]
struct Next {}

impl Event for Next {
    const NAME: &'static str = "rmod:action/bench/next";
}

/// Says what was placed, in every frame.
fn say_placed(placed: Query<(Entity, Ref<Placed>)>, shown: EventWriter<Shown>) {
    for (entity, placed) in placed {
        println!("scene: {}", placed.0);
        shown.write_about(&entity, Shown {});
    }
}

fn next_scene(next: EventReader<Next>, mut scenes: Query<Mut<Scene>>) {
    if let Some((entity, Next {})) = next.read().next() {
        assert!(entity.is_none());
        let mut scene = scenes.next().expect("it is there from the start");
        scene.name = "two".to_owned();
    }
}

/// There are never both, so it is not run.
fn never(_: Res<Count>, _: Res<Done>) {
    println!("interface: wrong");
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
