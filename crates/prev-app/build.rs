//! Stamp the app and link its native preview provider.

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

/// The commit prev is built from, with `+` when the working tree has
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

/// The time of the build, in UTC, as "YYYY-MM-DD HH:MM".
fn built_at() -> String {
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
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// Human-readable build date, e.g. "Dec 4, 2026".
fn built_date() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64);
    let days = seconds.div_euclid(86_400);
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
    let name = MONTHS.get((month - 1) as usize).copied().unwrap_or("");
    format!("{name} {day}, {year:04}")
}

fn main() {
    if std::env::var_os("CARGO_FEATURE_PUBLIC_UPDATES").is_some() {
        println!("cargo:rerun-if-changed=updater");
        let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
        assert!(
            std::process::Command::new("/usr/bin/swiftc")
                .args([
                    "-O",
                    "-target",
                    "arm64-apple-macos15",
                    "updater/Update.swift",
                    "updater/Swap.swift",
                    "updater/main.swift",
                    "-o"
                ])
                .arg(out.join("cove-update"))
                .status()
                .expect("Swift compiler")
                .success()
        );
    }
    // Integration tests link the library without cfg(test). Mirror the dev
    // dependency's test-support feature without a dependency on ourselves.
    println!("cargo::rustc-check-cfg=cfg(headless)");
    if std::env::var("DEP_PREV_CHROME_HEADLESS").as_deref() == Ok("true") {
        println!("cargo::rustc-cfg=headless");
    }

    println!("cargo:rustc-link-lib=framework=QuickLookThumbnailing");
    // One version pair for About, Settings and the signed Mac bundle.
    let [version, build] = include_str!("../prev/COVE_VERSION")
        .split_whitespace()
        .collect::<Vec<_>>()
        .try_into()
        .expect("COVE_VERSION must contain the release and build numbers");
    println!("cargo:rerun-if-env-changed=COVE_STAMP_BUILD");
    let stamp_release = std::env::var("PROFILE").as_deref() != Ok("debug")
        || std::env::var_os("COVE_STAMP_BUILD").is_some();
    println!("cargo:rustc-env=COVE_VERSION={version}");
    println!("cargo:rustc-env=COVE_BUILD={build}");
    println!("cargo:rustc-env=PREV_COMMIT={}", commit());
    println!(
        "cargo:rustc-env=PREV_BUILT={}",
        if stamp_release {
            built_at()
        } else {
            "dev".to_owned()
        }
    );
    println!("cargo:rustc-env=COVE_BUILT_DATE={}", built_date());
    // Watch version/build metadata on every build. Only watch
    // git HEAD/index and workspace source directories on release/local-install
    // or explicitly stamped builds (COVE_STAMP_BUILD=1) so committing, staging,
    // or editing sibling crates during dev/test runs does not trigger build.rs
    // or invalidate rustc/sccache keys when prev itself did not change.
    // Cargo reruns this script on every build when a watched path does not
    // exist: watch only what is there.
    let mut watched: Vec<std::path::PathBuf> = ["../prev/COVE_VERSION", "../../BUILD"]
        .map(std::path::PathBuf::from)
        .into();
    if stamp_release {
        watched.extend(["../../crates", "../../vendor"].map(std::path::PathBuf::from));
        watched.extend(["HEAD", "index"].into_iter().filter_map(git_path));
    }
    for path in watched.iter().filter(|path| path.exists()) {
        println!("cargo:rerun-if-changed={}", path.display());
    }
}
