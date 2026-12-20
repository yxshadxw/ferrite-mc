#![cfg_attr(windows, windows_subsystem = "windows")]

//! Ferrite benchmark harness (`ferrite-bench`).
//!
//! On Windows, launching with no arguments (or `--gui`) opens the native Tauri 2 Liquid Glass
//! benchmark UI. Passing `--cli` or a bot count (e.g. `ferrite-bench 200`) runs the headless
//! in-process benchmark directly, matching `examples/bots.rs`.

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod harness;
#[cfg(windows)]
mod tauri_gui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    #[cfg(windows)]
    {
        let wants_gui = args.is_empty() || args.iter().any(|a| a == "--gui");
        let wants_cli = args.iter().any(|a| a == "--cli" || a == "--headless");
        if wants_gui && !wants_cli {
            if let Err(err) = tauri_gui::run() {
                eprintln!("Ferrite Bench GUI error: {err:#}");
                std::process::exit(1);
            }
            return;
        }
    }

    let bots = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .find_map(|a| a.parse::<usize>().ok())
        .unwrap_or(200);

    harness::run_cli(bots);
}

#[cfg(test)]
mod ui_tests {
    /// The harness prints `rss_peak_mb` and `rss_growth_mb` between `rss_mb` and `cpu_percent`;
    /// a UI pattern that required them to be adjacent left the whole comparison panel empty.
    #[test]
    fn the_summary_pattern_allows_fields_between_rss_and_cpu() {
        let ui = include_str!("../ui/app.js");
        assert!(ui.contains(r"rss_mb=([\d.]+),.*?\bcpu_percent="));
    }

    /// Every `data-i18n` label on the page must exist in both the Korean and English tables;
    /// a missing entry silently kept the Korean text on the English UI.
    #[test]
    fn every_translated_label_has_korean_and_english_text() {
        let html = include_str!("../ui/index.html");
        let ui = include_str!("../ui/app.js");
        for attr in [
            "data-i18n",
            "data-i18n-aria",
            "data-i18n-title",
            "data-i18n-placeholder",
        ] {
            let needle = format!("{attr}=\"");
            for part in html.split(&needle).skip(1) {
                let key = part.split('"').next().unwrap_or("");
                if key.is_empty() {
                    continue;
                }
                let marker = format!("{key}:");
                assert!(
                    ui.matches(&marker).count() >= 2,
                    "missing Korean or English text for {key}"
                );
            }
        }
    }
}
