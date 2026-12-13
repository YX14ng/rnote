//! Loading and saving `.rnote` files of the current format version straight to and from the
//! engine's types.
//!
//! The general loader first builds the whole document as untyped JSON and converts it from
//! there, which for a big notebook took seconds and several times its size in memory.

use super::{RnoteFile, decompress_from_gzip};
use crate::engine::EngineSnapshot;
use crate::fileformats::FileFormatLoader;
use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::io::{BufWriter, Write};

/// The first version written in the current format.
const CURRENT_SINCE: &str = ">=0.15.0";

#[derive(Deserialize)]
struct CurrentFile {
    version: semver::Version,
    data: CurrentData,
}

#[derive(Deserialize)]
struct CurrentData {
    engine_snapshot: EngineSnapshot,
}

#[derive(Serialize)]
struct CurrentFileRef<'a> {
    version: semver::Version,
    data: CurrentDataRef<'a>,
}

#[derive(Serialize)]
struct CurrentDataRef<'a> {
    engine_snapshot: &'a EngineSnapshot,
}

/// Loads the engine snapshot of a `.rnote` file of any version.
pub(crate) fn load_snapshot(bytes: &[u8]) -> anyhow::Result<EngineSnapshot> {
    let json = decompress_from_gzip(bytes).context("decompressing bytes failed.")?;
    let current = semver::VersionReq::parse(CURRENT_SINCE).expect("a valid version requirement");
    // Older versions may also fit the current types, filled with defaults: only the version
    // tells them apart.
    if let Ok(file) = serde_json::from_slice::<CurrentFile>(&json)
        && current.matches(&file.version)
    {
        return Ok(file.data.engine_snapshot);
    }
    drop(json);
    let file = RnoteFile::load_from_bytes(bytes)?;
    ijson::from_value(&file.engine_snapshot).context("deserializing the engine snapshot failed.")
}

/// Saves the engine snapshot as the bytes of a `.rnote` file.
pub(crate) fn save_snapshot(snapshot: &EngineSnapshot) -> anyhow::Result<Vec<u8>> {
    const BUFFER: usize = 1 << 16;
    let file = CurrentFileRef {
        version: semver::Version::parse(RnoteFile::SEMVER)
            .context("parsing the version failed.")?,
        data: CurrentDataRef {
            engine_snapshot: snapshot,
        },
    };
    let encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::new(5));
    let mut writer = BufWriter::with_capacity(BUFFER, encoder);
    serde_json::to_writer(&mut writer, &file).context("serializing the rnote file failed.")?;
    writer.flush()?;
    let encoder = writer.into_inner().map_err(|e| e.into_error())?;
    Ok(encoder.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> Vec<u8> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../misc/file-tests")
            .join(name);
        std::fs::read(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
    }

    /// The general loader, going through untyped JSON and converting older versions.
    fn loaded_the_general_way(bytes: &[u8]) -> EngineSnapshot {
        let file = RnoteFile::load_from_bytes(bytes).unwrap();
        ijson::from_value(&file.engine_snapshot).unwrap()
    }

    fn json(snapshot: &EngineSnapshot) -> serde_json::Value {
        serde_json::to_value(snapshot).unwrap()
    }

    #[test]
    fn every_version_loads_as_the_general_loader_does() {
        for name in [
            "v0-15-0-test.rnote",
            "v0-14-2-test.rnote",
            "v0-9-0-test.rnote",
            "v0-6-0-test.rnote",
            "v0-5-13-test.rnote",
            "v0-5-5-test.rnote",
        ] {
            let bytes = fixture(name);

            let loaded = load_snapshot(&bytes).unwrap();

            assert_eq!(
                json(&loaded),
                json(&loaded_the_general_way(&bytes)),
                "{name}"
            );
        }
    }

    #[test]
    fn saved_bytes_load_back_the_same_document() {
        let original = load_snapshot(&fixture("v0-15-0-test.rnote")).unwrap();

        let saved = save_snapshot(&original).unwrap();

        assert_eq!(json(&loaded_the_general_way(&saved)), json(&original));
    }
}
