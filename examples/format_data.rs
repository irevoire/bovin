//! Small helper I made to extract the data out of my temperature server.
//! It's in jsonlines and looking like that initially:
//! ```
//! {"id":"6d7d1816-9794-4c7c-b763-78592095a92a","time":"2026-12-03T18:05:00.95242Z","received_at":"2026-12-03T18:04:57.256515Z","error":"Timeout(Response)"}
//! {"id":"1df95d3b-d790-4a79-99ae-a6e2f1416468","time":"2026-12-03T18:05:18.709047Z","received_at":"2026-12-03T18:04:56.814356Z","temperature":17.5,"humidity":60.5}
//! {"id":"1fb5f266-aa60-4672-885b-90997ecd2c3c","time":"2026-12-03T18:05:12.874686Z","received_at":"2026-12-03T18:04:56.638401Z","temperature":16.3,"humidity":73.8}
//! {"id":"d8bf57bb-1c9b-4f85-bd68-80f341a2cd57","time":"2026-12-03T18:05:13.772467Z","received_at":"2026-12-03T18:04:56.375685Z","temperature":16.5,"humidity":52.1}
//! {"id":"65bd43d7-c0d7-43e4-b6c1-4dee4af106a6","time":"2026-12-03T18:04:42.757409Z","received_at":"2026-12-03T18:04:56.353707Z","temperature":16.2,"humidity":53.6}
//! {"id":"7b8303d4-b0b9-4e59-9368-5687b4019212","time":"2026-12-03T18:05:10.677303Z","received_at":"2026-12-03T18:04:56.317935Z","temperature":18.2,"humidity":51.9}
//! {"id":"7e7a14d3-867f-458f-8c74-d1954cefea71","time":"2026-12-03T18:05:11.560535Z","received_at":"2026-12-03T18:04:52.875919Z","temperature":16.3,"humidity":56.5}
//! {"id":"6d7d1816-9794-4c7c-b763-78592095a92a","time":"2026-12-03T18:04:55.895546Z","received_at":"2026-12-03T18:04:52.199027Z","error":"Timeout(Response)"}
//! {"id":"1df95d3b-d790-4a79-99ae-a6e2f1416468","time":"2026-12-03T18:05:13.633792Z","received_at":"2026-12-03T18:04:51.739926Z","error":"Timeout(BitEnd(37))"}
//! {"id":"1fb5f266-aa60-4672-885b-90997ecd2c3c","time":"2026-12-03T18:05:07.797291Z","received_at":"2026-12-03T18:04:51.554326Z","temperature":16.3,"humidity":73.7}
//! {"id":"d8bf57bb-1c9b-4f85-bd68-80f341a2cd57","time":"2026-12-03T18:05:08.730064Z","received_at":"2026-12-03T18:04:51.332662Z","temperature":16.5,"humidity":52.0}
//! ```
//!
//! This script converts the json lines into three files we're going to uses for the benchmarks,
//! all the numbers are written one after the others in little-endian and that's what they contains:
//! - `timestamps.bin.zst`: the `time` of every reading, even the errors, as a
//!   `u64` of microseconds since the Unix epoch.
//! - `temperatures.bin.zst`: the `temperature` in tenths of a degree, as a `u16`.
//! - `humidities.bin.zst`: the `humidity` in tenths of a percent, as a `u16`.
//!
//! `cargo run --release --example format_data -- [input] [output dir]`,
//! by default `data.jsonl` and `data/`.

use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};

use jiff::Timestamp;
use serde::Deserialize;

/// One line of `data.jsonl`. The ones where the sensor didn't answer have an
/// `error` in place of the temperature and humidity.
#[derive(Deserialize)]
struct Reading {
    time: Timestamp,
    temperature: Option<f64>,
    humidity: Option<f64>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let input = args.next().unwrap_or_else(|| "data.jsonl".into());
    let output = args.next().unwrap_or_else(|| "data".into());
    fs::create_dir_all(&output)?;

    let create = |name| -> std::io::Result<_> {
        let file = File::create(format!("{output}/{name}.zst"))?;
        Ok(BufWriter::new(zstd::Encoder::new(file, 19)?))
    };
    let mut timestamps = create("timestamps.bin")?;
    let mut temperatures = create("temperatures.bin")?;
    let mut humidities = create("humidities.bin")?;

    let input = BufReader::new(File::open(input)?);
    for reading in serde_json::Deserializer::from_reader(input).into_iter::<Reading>() {
        let reading = reading?;
        let time = u64::try_from(reading.time.as_microsecond())?;
        timestamps.write_all(&time.to_le_bytes())?;
        if let (Some(temperature), Some(humidity)) = (reading.temperature, reading.humidity) {
            temperatures.write_all(&tenths(temperature).to_le_bytes())?;
            humidities.write_all(&tenths(humidity).to_le_bytes())?;
        }
    }

    for file in [timestamps, temperatures, humidities] {
        file.into_inner().map_err(|e| e.into_error())?.finish()?;
    }
    Ok(())
}

/// `12.3` as `123`.
fn tenths(n: f64) -> u16 {
    let tenths = (n * 10.0).round();
    assert!(
        (0.0..=u16::MAX.into()).contains(&tenths),
        "{n} doesn't fit a u16 in tenths"
    );
    tenths as u16
}
