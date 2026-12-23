/// Pack each locale separately so the loader can request just the files it needs.
#[allow(
    clippy::disallowed_methods,
    reason = "Only create generated assets in Cargo's OUT_DIR"
)]
fn pack_translations() -> std::io::Result<()> {
    use std::fs;
    use std::io::Write;

    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let mut files = Vec::new();
    if std::env::var_os("CARGO_FEATURE_ALL_LOCALES").is_some() {
        // Watch for newly added languages as well as edits to existing files.
        println!("cargo:rerun-if-changed=../../i18n");
        for entry in fs::read_dir("../../i18n")? {
            let entry = entry?;
            if entry.path().join("prev.ftl").is_file() {
                files.push(entry.file_name());
            }
        }
        files.sort();
    } else {
        files.push("en".into());
    }
    let mut index = fs::File::create(out.join("translations.rs"))?;
    writeln!(index, "&[")?;
    for (i, tag) in files.iter().enumerate() {
        let tag = tag.to_str().expect("language tag must be UTF-8");
        let name = format!("{tag}/prev.ftl");
        println!("cargo:rerun-if-changed=../../i18n/{name}");
        let packed = format!("locale-{i}.gz");
        let mut encoder = flate2::write::GzEncoder::new(
            fs::File::create(out.join(&packed))?,
            flate2::Compression::best(),
        );
        // Notes to translators are for the source, not for every start.
        let text = fs::read_to_string(format!("../../i18n/{name}"))?;
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            writeln!(encoder, "{line}")?;
        }
        encoder.finish()?;
        writeln!(index, "    ({name:?}, include_bytes!({packed:?})),")?;
    }
    writeln!(index, "]")
}

fn main() {
    // Tells direct dependants whether this crate was built for headless tests.
    println!(
        "cargo::metadata=headless={}",
        cfg!(feature = "test-support")
    );
    pack_translations().expect("pack Fluent translations");
}
