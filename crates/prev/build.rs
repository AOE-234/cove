//! Restrict macOS binary exports to `_main`.
fn main() {
    println!("cargo:rustc-link-arg-bin=prev=-Wl,-exported_symbol,_main");
}
