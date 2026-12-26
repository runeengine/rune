// The target this crate is built for, such as `x86_64-pc-windows-msvc`: a front installs
// runtimes built for its own target.
fn main() {
    let target = std::env::var("TARGET").expect("cargo sets TARGET for build scripts");
    println!("cargo:rustc-env=RUNE_TOOLCHAIN_TARGET={target}");
}
