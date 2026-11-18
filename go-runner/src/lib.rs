use crate::{
    prelude::*,
    results::{raw_result::RawResult, walltime_results::WalltimeBenchmark},
};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
};

pub mod cli;
pub mod prelude;
pub mod results;
pub mod runner;

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[cfg(test)]
mod integration_tests;

/// Builds and runs the specified Go project benchmarks, writing results to the .codspeed folder.
pub fn run_benchmarks<P: AsRef<Path>>(
    profile_dir: P,
    project_dir: P,
    cli: &crate::cli::Cli,
) -> anyhow::Result<()> {
    if let Err(error) = runner::run(&profile_dir, &project_dir, cli) {
        bail!("Failed to run benchmarks: {error}");
    }

    let profile_dir = profile_dir.as_ref().to_path_buf();
    collect_walltime_results(&profile_dir).unwrap();

    Ok(())
}

// TODO: This should be merged with codspeed-rust/codspeed/walltime_results.rs
pub fn collect_walltime_results(profile_dir: &Path) -> anyhow::Result<()> {
    let mut benchmarks_by_pid: HashMap<u32, Vec<WalltimeBenchmark>> = HashMap::new();

    let raw_results_dir = profile_dir.join("raw_results");
    for (pid, walltime_result) in RawResult::parse_folder(&raw_results_dir)?.into_iter() {
        benchmarks_by_pid
            .entry(pid)
            .or_default()
            .push(walltime_result);
    }

    for (pid, walltime_benchmarks) in benchmarks_by_pid {
        let creator = results::walltime_results::Creator {
            name: "codspeed-go".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            pid,
        };
        let results_dir = profile_dir.join("results");
        std::fs::create_dir_all(&results_dir)?;

        let results_file = results_dir.join(format!("{pid}.json"));
        let walltime_results =
            results::walltime_results::WalltimeResults::new(walltime_benchmarks, creator)?;
        let mut writer = BufWriter::new(File::create(&results_file)?);
        serde_json::to_writer(&mut writer, &walltime_results)?;
        writer.flush()?;
        info!("Results written to {results_file:?}");
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_collect_walltime_results_writes_percentiles_and_rounds() {
        let profile_dir = tempfile::TempDir::new().unwrap();
        let raw_results_dir = profile_dir.path().join("raw_results");
        std::fs::create_dir_all(&raw_results_dir).unwrap();
        std::fs::write(
            raw_results_dir.join("bench.json"),
            serde_json::json!({
                "name": "BenchmarkFoo",
                "uri": "pkg/foo_test.go::BenchmarkFoo",
                "pid": 42,
                "codspeed_time_per_round_ns": [3000, 1000, 2000],
                "codspeed_iters_per_round": [3, 1, 2],
            })
            .to_string(),
        )
        .unwrap();

        collect_walltime_results(profile_dir.path()).unwrap();

        let results: serde_json::Value = serde_json::from_slice(
            &std::fs::read(profile_dir.path().join("results/42.json")).unwrap(),
        )
        .unwrap();
        let benchmark = &results["benchmarks"][0];
        assert_eq!(
            benchmark["stats"]["percentiles_ns"]
                .as_array()
                .unwrap()
                .len(),
            99
        );
        assert_eq!(
            benchmark["walltime_rounds"],
            serde_json::json!({
                "times_per_round_ns": [3000, 1000, 2000],
                "iters_per_round": [3, 1, 2],
            })
        );
    }
}
