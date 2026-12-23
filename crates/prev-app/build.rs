//! Puts the version, the commit and the time of the build in the program.

fn git(args: &[&str]) -> Option<String> {
    std::process::Command::new("git")
        .args(args)
        .current_dir("../..")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Where git keeps `name` for this checkout. In a worktree `.git` is a
/// file, and `HEAD` and the index live elsewhere.
fn git_path(name: &str) -> Option<std::path::PathBuf> {
    let path = std::path::PathBuf::from(git(&["rev-parse", "--git-path", name])?);
    Some(if path.is_absolute() {
        path
    } else {
        std::path::Path::new("../..").join(path)
    })
}

/// The commit Cove is built from, with `+` when the working tree has
/// changes: from git, or from a `BUILD` file beside the workspace for
/// copies of the source without `.git`.
fn commit() -> String {
    match git(&["rev-parse", "--short=7", "HEAD"]) {
        Some(hash) => {
            let dirty = git(&["status", "--porcelain", "--untracked-files=no"])
                .is_some_and(|status| !status.is_empty());
            format!("{hash}{}", if dirty { "+" } else { "" })
        }
        None => std::fs::read_to_string("../../BUILD")
            .map(|text| text.trim().to_owned())
            .unwrap_or_else(|_| "unknown".to_owned()),
    }
}

/// When this was built, in UTC, as "2026-12-04 21:30" and "Dec 4, 2026".
fn built() -> (String, String) {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Days since 1970 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let name = MONTHS[(month - 1) as usize];
    (
        format!(
            "{year:04}-{month:02}-{day:02} {:02}:{:02}",
            rest / 3600,
            rest % 3600 / 60
        ),
        format!("{name} {day}, {year:04}"),
    )
}

/// Packs the licenses the installer puts beside the program.
#[expect(
    clippy::disallowed_methods,
    reason = "Writes into the build's own folder"
)]
fn pack_licenses() -> std::io::Result<()> {
    const TEXTS: &str = "../../docs/Licenses.txt";
    println!("cargo:rerun-if-changed={TEXTS}");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let packed = std::fs::File::create(out.join("licenses.gz"))?;
    let mut encoder = flate2::write::GzEncoder::new(packed, flate2::Compression::best());
    std::io::copy(&mut std::fs::File::open(TEXTS)?, &mut encoder)?;
    encoder.finish().map(drop)
}

fn main() {
    pack_licenses().expect("pack docs/Licenses.txt");
    // Integration tests link the library without cfg(test). Mirror the dev
    // dependency's test-support feature without a dependency on ourselves.
    println!("cargo::rustc-check-cfg=cfg(headless)");
    if std::env::var("DEP_PREV_CHROME_HEADLESS").as_deref() == Ok("true") {
        println!("cargo::rustc-cfg=headless");
    }

    // One version pair for About, Settings and the program file.
    let [version, build] = include_str!("../prev/COVE_VERSION")
        .split_whitespace()
        .collect::<Vec<_>>()
        .try_into()
        .expect("COVE_VERSION must contain the release and build numbers");
    let release = std::env::var("PROFILE").as_deref() != Ok("debug");
    let (built_at, built_date) = built();
    println!("cargo:rustc-env=COVE_VERSION={version}");
    println!("cargo:rustc-env=COVE_BUILD={build}");
    println!("cargo:rustc-env=PREV_COMMIT={}", commit());
    println!(
        "cargo:rustc-env=PREV_BUILT={}",
        if release { &built_at } else { "dev" }
    );
    println!("cargo:rustc-env=COVE_BUILT_DATE={}", built_date);
    // Only a release build watches git and the other crates, so that saving a
    // checkpoint or editing one of them does not rebuild this crate for tests.
    // Cargo reruns this script on every build when a watched path does not
    // exist: watch only what is there.
    let mut watched: Vec<std::path::PathBuf> = ["../prev/COVE_VERSION", "../../BUILD"]
        .map(std::path::PathBuf::from)
        .into();
    if release {
        watched.extend(["../../crates", "../../vendor"].map(std::path::PathBuf::from));
        watched.extend(["HEAD", "index"].into_iter().filter_map(git_path));
    }
    for path in watched.iter().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
