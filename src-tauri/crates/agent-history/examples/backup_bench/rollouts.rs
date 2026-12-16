//! Size the two rollout populations by their native (on-disk) byte distributions.
//! The caller owns the source directory and all archive measurements.
use super::{MB, Result, Session, SourceRoot};

const FULL_MB: u64 = 4090;

pub(super) fn generate(root: &SourceRoot, mb: u64) -> Result<Vec<Session>> {
    let mut files = Vec::new();
    let mut native_sizes = Vec::new();
    for (compressed, count, total_mb, anchors) in [
        (false, 272, 890, [0.004, 1.1, 7.5, 44., 62.]),
        (true, 2723, 3200, [0.004, 0.24, 1.6, 17., 103.]),
    ] {
        let scale = mb as f64 / FULL_MB as f64;
        let n = ((count as f64 * scale).round() as usize).max(1);
        let total = total_mb as f64 * scale;
        // Keep the measured percentile endpoints. Fit the curvature between
        // them to the measured class total. A small smoke fixture caps its tail.
        let cap = (total / 4.).max(total / n as f64);
        let sizes = |power: f64| -> Vec<f64> {
            (1..=n)
                .map(|i| {
                    let q = i as f64 / n as f64;
                    let ranks = [0., 0.5, 0.9, 0.99, 1.];
                    let hi = ranks.iter().position(|&r| r >= q).unwrap();
                    let t = (q - ranks[hi - 1]) / (ranks[hi] - ranks[hi - 1]);
                    (anchors[hi - 1] + (anchors[hi] - anchors[hi - 1]) * t.powf(power)).min(cap)
                })
                .collect()
        };
        let (mut lo, mut hi) = (0.01, 64.);
        for _ in 0..36 {
            let mid = (lo + hi) / 2.;
            if sizes(mid).iter().sum::<f64>() > total {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let targets = sizes(hi);
        let normalize = total / targets.iter().sum::<f64>();
        for size in targets {
            let mut file = Session::new(root, files.len());
            if !compressed {
                file.path.set_extension("");
            }
            native_sizes.push((size * normalize * MB as f64) as u64);
            files.push(file);
        }
    }
    add_relations(root, &mut files, &native_sizes)?;
    let pairs = pair_threads(&mut files, &native_sizes);
    let mut actual_sizes = Vec::new();
    let mut classes: [Vec<u64>; 2] = Default::default();
    let mut reference_bytes = 0;
    for (session, bytes) in files.iter_mut().zip(native_sizes) {
        session.create(bytes)?;
        let size = session.path.metadata()?.len();
        actual_sizes.push(size);
        let compressed = session.path.extension().is_some_and(|e| e == "zst");
        classes[usize::from(compressed)].push(size);
        if !session.attachments.is_empty() {
            reference_bytes += size;
        }
    }
    for (compressed, mut actual) in [false, true].into_iter().zip(classes) {
        actual.sort_unstable();
        let n = actual.len();
        let percentile = |p: usize| actual[(n * p).div_ceil(100) - 1];
        println!(
            "rollout zstd={compressed} count={n} bytes={} p50={} p90={} p99={} max={}",
            actual.iter().sum::<u64>(),
            percentile(50),
            percentile(90),
            percentile(99),
            actual[n - 1]
        );
    }
    let lower: u64 = pairs.iter().map(|&(a, b)| actual_sizes[a].min(actual_sizes[b])).sum();
    let upper: u64 = pairs.iter().map(|&(a, b)| actual_sizes[a].max(actual_sizes[b])).sum();
    println!("rollout additional_sources={} bytes_between={lower}..={upper}", pairs.len());
    println!("rollout reference_bytes={reference_bytes}");
    Ok(files)
}

/// Keep both codec distributions intact while selecting a fixed file and byte share.
fn size_band(sizes: &[u64], count: usize, target: u64) -> Vec<usize> {
    let mut by_size: Vec<_> = (0..sizes.len()).collect();
    by_size.sort_by_key(|&i| sizes[i]);
    let mut total = by_size[..count].iter().map(|&i| sizes[i]).sum::<u64>();
    let mut best = (total.abs_diff(target), 0);
    for end in count..sizes.len() {
        total += sizes[by_size[end]] - sizes[by_size[end - count]];
        best = best.min((total.abs_diff(target), end + 1 - count));
    }
    by_size[best.1..best.1 + count].to_vec()
}

/// Directory order is filesystem-dependent. Pair adjacent sizes from a band
/// covering 19% of the bytes so either rollout contributes about the same share
/// when captured second. Each keeps its own physical ID, fork links and RNG.
fn pair_threads(files: &mut [Session], sizes: &[u64]) -> Vec<(usize, usize)> {
    let count = (files.len() * 4 + 50) / 100;
    let band = size_band(sizes, count * 2, sizes.iter().sum::<u64>() * 19 / 100);
    band.chunks_exact(2)
        .map(|pair| {
            let (a, b) = (pair[0], pair[1]);
            files[b].id = files[a].id.clone();
            (a, b)
        })
        .collect()
}

fn add_relations(root: &SourceRoot, files: &mut [Session], sizes: &[u64]) -> Result<()> {
    let count = ((files.len() * 74 + 500) / 1000).max(1);
    let band = size_band(sizes, count, sizes.iter().sum::<u64>() * 38 / 100);
    let mut references = 0_usize;
    let folder = root.root.join("images");
    std::fs::create_dir_all(&folder)?;
    for (rank, &i) in band.iter().enumerate() {
        let percentile = (100 * rank + 50) / count;
        let n = match percentile {
            0..13 => 1,
            13..56 => 2 + rank % 4,
            56..96 => 6 + rank % 45,
            _ => 51 + rank % 17,
        };
        for _ in 0..n {
            let file = format!("image-{references}.png");
            let path = if references % 5 == 0 {
                std::fs::write(folder.join(&file), file.as_bytes())?;
                format!("images/{file}")
            } else {
                format!("/outside-synthetic-grant/{file}")
            };
            files[i].attachments.push(path);
            references += 1;
        }
    }
    let forks = (files.len() * 26 + 500) / 1000;
    let stamp = chrono::DateTime::from_timestamp(1_794_312_000, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    for n in 0..forks {
        let i = ((n + 1) * files.len() / forks) - 1;
        let base = files[i - 1].id.clone();
        let bytes = super::rollout_header(&base, &stamp).to_string().len() + 1;
        files[i].base = Some((base, bytes));
    }
    println!(
        "rollout reference_files={count} references={references} inside={} forks={forks}",
        references.div_ceil(5)
    );
    Ok(())
}
