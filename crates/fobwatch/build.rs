//! Tells Cargo when to build the crate again.

fn main() {
    // `migrations!` reads the directory while it compiles. Without this, Cargo wouldn't notice a new file.
    println!("cargo::rerun-if-changed=database/migrations");
}
