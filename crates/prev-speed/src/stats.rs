//! Summary statistics for repeatable timing probes: median, p95, p99, min, max, IQR.

pub fn percentile(values: &[f64], share: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted_percentile(&sorted, share)
}

fn sorted_percentile(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * share).round() as usize]
}

pub fn sorted_median(sorted: &[f64]) -> f64 {
    if sorted.is_empty() {
        return 0.;
    }
    if sorted.len() % 2 == 1 {
        sorted[sorted.len() / 2]
    } else {
        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2.0
    }
}

pub fn format_ms(values: &[f64]) -> String {
    if values.is_empty() {
        return "n=0".into();
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let med = sorted_median(&sorted);
    let p95 = sorted_percentile(&sorted, 0.95);
    let p99 = sorted_percentile(&sorted, 0.99);
    let min = sorted[0];
    let max = *sorted.last().unwrap();
    let iqr = sorted_percentile(&sorted, 0.75) - sorted_percentile(&sorted, 0.25);
    format!(
        "median {med:.3} ms, p95 {p95:.3}, p99 {p99:.3}, min {min:.3}, max {max:.3}, iqr {iqr:.3} (n={})",
        sorted.len()
    )
}

/// The middle, the slowest tenth and the worst.
pub fn felt(values: &[f64]) -> String {
    format!(
        "middle {:.2} ms, slowest tenth {:.2}, worst {:.2} (n={})",
        percentile(values, 0.5),
        percentile(values, 0.9),
        percentile(values, 1.0),
        values.len()
    )
}
