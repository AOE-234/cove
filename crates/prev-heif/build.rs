//! Links the libraries packaging/windows/build-heif.zsh made.
fn main() {
    println!("cargo:rerun-if-env-changed=COVE_HEIF_DIR");
    let folder = std::env::var("COVE_HEIF_DIR")
        .expect("COVE_HEIF_DIR must name the folder packaging/windows/build-heif.zsh wrote");
    println!("cargo:rustc-link-search=native={folder}/lib");
    for library in ["heif", "de265", "aom", "kvazaar"] {
        println!("cargo:rustc-link-lib=static={library}");
    }
    // The C++ library and threads those use, linked in as well.
    for library in ["c++", "winpthread"] {
        println!("cargo:rustc-link-lib=static:-bundle={library}");
    }
}
