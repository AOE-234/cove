// Mirror prev-app's adapter selection. A normal workspace build exposes
// no driver capable of sending simulated events to native windows.
fn main() {
    println!("cargo::rustc-check-cfg=cfg(headless)");
    if std::env::var("DEP_PREV_CHROME_HEADLESS").as_deref() == Ok("true") {
        println!("cargo::rustc-cfg=headless");
    }
}
