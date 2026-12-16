use crate::prelude::*;
use anyhow::{Result, ensure};
use flate2::read::GzDecoder;
use std::path::Path;
use std::path::PathBuf;
use tar::Archive;
use tempfile::TempDir;

const INSTRUMENT_HOOKS_REPO: &str = "CodSpeedHQ/instrument-hooks";
const INSTRUMENT_HOOKS_COMMIT: &str = "b9ddb5bc654b2e6fa13eb18efcd3a45e7ecda0bb";

/// Get the instrument-hooks directory, downloading it to
/// `$TMPDIR/codspeed-instrument-hooks-{commit}/` if it doesn't exist yet.
///
/// The path is stable across runs because it is part of the overlay, see `get_overlay_files`.
pub fn download_instrument_hooks() -> Result<PathBuf> {
    // Allow overriding with a local path for development
    if let Ok(local_path) = std::env::var("CODSPEED_INSTRUMENT_HOOKS_DIR") {
        let path = PathBuf::from(local_path);
        ensure!(
            path.exists(),
            "CODSPEED_INSTRUMENT_HOOKS_DIR path does not exist: {:?}",
            path
        );
        debug!("Using local instrument-hooks at {:?}", path);
        return Ok(path);
    }

    let parent_dir = std::env::temp_dir();
    let hooks_dir = parent_dir.join(format!(
        "codspeed-instrument-hooks-{}",
        INSTRUMENT_HOOKS_COMMIT
    ));
    if hooks_dir.exists() {
        debug!("Using existing instrument-hooks at {:?}", hooks_dir);
        return Ok(hooks_dir);
    }

    debug!("Downloading instrument-hooks to {:?}", hooks_dir);
    let staging_dir = TempDir::new_in(&parent_dir)?;
    let unpacked_dir = unpack_instrument_hooks(staging_dir.path())?;

    // Concurrent runs may download at the same time: unpack into a private dir and move it in
    // place, so no run sees a partially extracted directory.
    if let Err(error) = std::fs::rename(&unpacked_dir, &hooks_dir) {
        ensure!(
            hooks_dir.exists(),
            "Failed to move instrument-hooks to {:?}: {}",
            hooks_dir,
            error
        );
    }

    Ok(hooks_dir)
}

fn unpack_instrument_hooks(dest: &Path) -> Result<PathBuf> {
    let url = format!(
        "https://github.com/{}/archive/{}.tar.gz",
        INSTRUMENT_HOOKS_REPO, INSTRUMENT_HOOKS_COMMIT
    );
    let content = reqwest::blocking::get(&url)?.bytes()?;
    Archive::new(GzDecoder::new(&*content)).unpack(dest)?;

    let unpacked_dir = dest.join(format!("instrument-hooks-{}", INSTRUMENT_HOOKS_COMMIT));
    ensure!(unpacked_dir.exists(), "Failed to download instrument-hooks");
    Ok(unpacked_dir)
}
