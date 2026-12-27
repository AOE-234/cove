#[test]
fn startup_reports_one_first_draw_per_process() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_prev-speed"))
        .args(["startup", "2"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(
        report.contains("Start screen") && report.contains("(n=2)"),
        "{report}"
    );
}
