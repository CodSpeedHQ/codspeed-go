use itertools::Itertools;
use rstest::rstest;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

use crate::prelude::*;
use crate::results::walltime_results::WalltimeResults;

fn assert_results_snapshots(profile_dir: &Path, project_name: &str) {
    let glob_pattern = profile_dir.join("results");
    if !glob_pattern.exists() {
        eprintln!("No results found for project: {project_name}");
        return;
    }

    let files = std::fs::read_dir(&glob_pattern)
        .expect("Failed to read results directory")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .map(|path| {
            let file = std::fs::File::open(&path).unwrap();
            serde_json::from_reader::<_, WalltimeResults>(file).unwrap()
        })
        // Ensure we have the correct order for multiple test executables
        .sorted_by_cached_key(|r| {
            r.benchmarks
                .iter()
                .map(|b| b.metadata.uri.clone())
                .sorted()
                .join(";")
        })
        .collect::<Vec<_>>();

    let mut results = files
        .into_iter()
        .map(|mut content| {
            content
                .benchmarks
                .sort_by_cached_key(|b| b.metadata.name.clone());
            content
        })
        .collect::<Vec<_>>();

    // Sort all results to ensure deterministic snapshot order
    results.sort_by_cached_key(|r| {
        r.benchmarks
            .iter()
            .map(|b| b.metadata.uri.clone())
            .sorted()
            .join(";")
    });

    let _guard = {
        let mut settings = insta::Settings::clone_current();
        settings.set_snapshot_suffix(project_name.to_string());
        settings.bind_to_scope()
    };

    insta::assert_json_snapshot!(results, {
        "[].creator.pid" => "[pid]",
        "[].creator.version" => "[version]",
        "[].benchmarks[].stats" => "[stats]",
        "[].benchmarks[].walltime_rounds" => "[walltime_rounds]",
    });
}

#[rstest]
#[case::fzf("fzf")]
#[case::opentelemetry_go("opentelemetry-go")]
#[case::golang_benchmarks("golang-benchmarks")]
#[case::zerolog("zerolog")]
#[case::zap("zap")]
#[case::fuego("fuego")]
#[case::cli_runtime("cli-runtime")]
#[case::quic_go("quic-go")]
#[case::example("example")]
#[case::example_with_helper("example-with-helper")]
#[case::example_with_main("example-with-main")]
#[case::example_with_dot_go_folder("example-with-dot-go-folder")]
#[case::example_with_vendor("example-with-vendor")]
#[case::example_with_test_package("example-with-test-package")]
#[case::example_with_replace("example-with-replace")]
#[test_log::test]
fn test_build_and_run(#[case] project_name: &str) {
    let project_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("testdata/projects")
        .join(project_name);

    if !can_build_project(&project_dir) {
        warn!(
            "Skipping project {} because it requires a different Go version",
            project_name
        );
        return;
    }

    let temp_dir = TempDir::new().unwrap();
    let profile_dir = temp_dir.path().join("profile");
    let cli = crate::cli::Cli {
        benchtime: "1x".into(),
        ..Default::default()
    };
    if let Err(error) = crate::run_benchmarks(&*profile_dir, project_dir.as_path(), &cli) {
        panic!("Benchmarks couldn't run: {error}");
    }

    assert_results_snapshots(&profile_dir, project_name);
}

/// Runs one benchmark of the example project and returns its `stats`, or `None` when the example
/// requires a different Go version.
fn run_example_benchmark(bench_name: &str, benchtime: &str) -> Option<serde_json::Value> {
    let project_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/projects/example");
    if !can_build_project(&project_dir) {
        warn!("Skipping {bench_name} because the example requires a different Go version");
        return None;
    }

    let temp_dir = TempDir::new().unwrap();
    let profile_dir = temp_dir.path().join("profile");
    let cli = crate::cli::Cli {
        bench: format!("^{bench_name}$"),
        benchtime: benchtime.into(),
        packages: vec![".".into()],
    };
    if let Err(error) = crate::run_benchmarks(&*profile_dir, project_dir.as_path(), &cli) {
        panic!("Benchmarks couldn't run: {error}");
    }

    let results = std::fs::read_dir(profile_dir.join("results"))
        .expect("Failed to read results directory")
        .map(|entry| {
            let file = std::fs::File::open(entry.unwrap().path()).unwrap();
            serde_json::from_reader::<_, serde_json::Value>(file).unwrap()
        })
        .collect::<Vec<_>>();
    let benchmark = results
        .iter()
        .flat_map(|result| result["benchmarks"].as_array().unwrap())
        .find(|benchmark| benchmark["name"] == bench_name)
        .expect("Benchmark result not found");
    Some(benchmark["stats"].clone())
}

/// A `b.Loop()` round must include the timed work that runs before `b.StopTimer()`, even when
/// `b.StartTimer()` is called again before the next `b.Loop()`.
#[test_log::test]
fn test_b_loop_round_includes_work_before_stop_timer() {
    // The benchmark sleeps 1ms with the timer running in each iteration.
    const MIN_ROUND_NS: f64 = 1_000_000.0;

    let Some(stats) = run_example_benchmark("BenchmarkWithTeardownInLoopModern", "1x") else {
        return;
    };
    let min_ns = stats["min_ns"].as_f64().unwrap();
    assert!(
        min_ns >= MIN_ROUND_NS,
        "Round of {min_ns}ns does not include the timed work"
    );
}

/// `b.ResetTimer()` inside `b.Loop()` discards the iterations before it.
#[test_log::test]
fn test_b_loop_reset_timer_drops_earlier_iterations() {
    // Kept iterations sleep 1ms, reset ones 11ms.
    const MIN_ROUND_NS: f64 = 1_000_000.0;
    const MAX_ROUND_NS: f64 = 5_000_000.0;

    let Some(stats) = run_example_benchmark("BenchmarkResetAfterSlowIterationsModern", "50ms")
    else {
        return;
    };
    let min_ns = stats["min_ns"].as_f64().unwrap();
    let max_ns = stats["max_ns"].as_f64().unwrap();
    assert!(
        min_ns >= MIN_ROUND_NS,
        "Round of {min_ns}ns does not include the timed work"
    );
    assert!(
        max_ns < MAX_ROUND_NS,
        "Reset iteration of {max_ns}ns was kept"
    );
}

/// Every measured round of a `b.N` benchmark is reported, not only the last one.
#[test_log::test]
fn test_b_n_reports_every_round() {
    let Some(stats) = run_example_benchmark("BenchmarkShortWorkTraditional", "100ms") else {
        return;
    };
    let rounds = stats["rounds"].as_u64().unwrap();
    assert!(rounds > 1, "Only {rounds} round was reported");

    // A 100ms run targets ~1ms per round. Losing the warmup duration gives ~10ms instead.
    let round_ns = stats["median_ns"].as_f64().unwrap() * stats["iter_per_round"].as_f64().unwrap();
    assert!(round_ns < 5_000_000.0, "Median round took {round_ns}ns");
}

/// `-benchtime=Nx` reports exactly one round of N iterations.
#[test_log::test]
fn test_b_n_fixed_iterations_run_one_round() {
    let Some(stats) = run_example_benchmark("BenchmarkShortWorkTraditional", "10x") else {
        return;
    };
    assert_eq!(stats["rounds"].as_u64(), Some(1));
    assert_eq!(stats["iter_per_round"].as_u64(), Some(10));
}

/// Setup before `b.ResetTimer()` that takes longer than the warmup must not limit `b.N`.
#[test_log::test]
fn test_b_n_setup_does_not_limit_iterations() {
    // The warmup of a 100ms benchtime is 10ms, the benchmark setup takes 150ms.
    const BENCHTIME: &str = "100ms";
    // Counting setup would stop warmup at the first step of 100 iterations.
    const FIRST_WARMUP_ITERS: u64 = 100;

    let Some(stats) = run_example_benchmark("BenchmarkShortWorkAfterSetupTraditional", BENCHTIME)
    else {
        return;
    };
    let iter_per_round = stats["iter_per_round"].as_u64().unwrap();
    assert!(
        iter_per_round > FIRST_WARMUP_ITERS,
        "Setup limited the benchmark to {iter_per_round} iterations per round"
    );
}

fn can_build_project(project_dir: &Path) -> bool {
    if let Some(required_version) = project_go_version(project_dir) {
        let current_version = go_version().unwrap();
        info!(
            "Project requires Go {}, current version is {}",
            required_version, current_version
        );
        required_version.matches(&current_version)
    } else {
        true
    }
}

fn go_version() -> anyhow::Result<semver::Version> {
    use anyhow::Context;

    let output = std::process::Command::new("go").arg("version").output()?;
    if !output.status.success() {
        panic!("Failed to get Go version");
    }
    let output = String::from_utf8_lossy(&output.stdout);

    // Example output: go version go1.24.9 linux/amd64
    let go_version_str = output
        .split_whitespace()
        .nth(2)
        .context("Failed to parse Go version")?
        .strip_prefix("go")
        .context("Failed to strip 'go' prefix")?;
    Ok(semver::Version::parse(go_version_str)?)
}

// Check whether the go.mod expects a specific Go version, and skip the test if not met
fn project_go_version(project_dir: &Path) -> Option<semver::VersionReq> {
    let go_mod_path = project_dir.join("go.mod");
    if !go_mod_path.exists() {
        return None;
    }

    let go_mod_content = std::fs::read_to_string(go_mod_path).unwrap_or_default();
    for line in go_mod_content.lines() {
        let Some(version_str) = line.strip_prefix("go ") else {
            continue;
        };

        return semver::VersionReq::parse(version_str).ok();
    }

    None
}
