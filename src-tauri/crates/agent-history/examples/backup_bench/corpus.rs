//! Generate deterministic tool roots with the measured file mix and size tails.
//! The benchmark driver owns archive creation, mutations and timing.
use super::{MB, Result, Session, SourceRoot, fs, json, text};

const FULL_MB: f64 = 17_500.0;

fn count(full: usize, mb: u64) -> usize {
    (full as f64 * mb as f64 / FULL_MB).round().max(1.) as usize
}

// Sample each class separately. Reserve the last rank for the tail, scaling its
// maximum with the sample size so it fits even the smallest smoke workload.
fn sizes(full: usize, mb: u64, kb: [f64; 7]) -> Vec<f64> {
    let n = count(full, mb);
    let quantiles = [0., 0.25, 0.5, 0.75, 0.9, 0.99, 1.];
    let mut sizes = Vec::with_capacity(n);
    for i in 0..n - 1 {
        let q = (i as f64 + 0.5) / n as f64;
        let hi = quantiles.iter().position(|&v| v >= q).unwrap();
        let weight = (q - quantiles[hi - 1]) / (quantiles[hi] - quantiles[hi - 1]);
        sizes.push(1000. * kb[hi - 1] * (kb[hi] / kb[hi - 1]).powf(weight));
    }
    sizes.push(1000. * kb[6] * (mb as f64 / FULL_MB).sqrt());
    sizes
}

// The largest family is deliberately represented even in a downsample. Allocate
// the remaining children by rank while retaining a median of about five.
fn families(parents: usize, children: usize, mb: u64) -> Vec<usize> {
    let n = count(228, mb).min(parents).min(children);
    let top = (987. * (mb as f64 / FULL_MB).sqrt()).round() as usize;
    let first = top.min(children - (n - 1));
    let mut groups = vec![first];
    let mut remaining = children - first;
    let weights: Vec<f64> = (1..n)
        .map(|i| {
            let rank = (i as f64 * 228. / n as f64).round() as usize;
            let top = [987., 238., 160., 159., 110., 105., 104., 102., 97., 94.];
            if rank < 10 {
                top[rank]
            } else {
                let anchors: [(usize, f64); 4] = [(9, 94.), (23, 43.), (114, 5.), (228, 1.)];
                let pair = anchors.windows(2).find(|p| rank <= p[1].0).unwrap();
                let [(a, x), (b, y)] = [pair[0], pair[1]];
                x * (y / x).powf((rank - a) as f64 / (b - a) as f64)
            }
        })
        .collect();
    let mut total: f64 = weights.iter().sum();
    for (i, &weight) in weights.iter().enumerate() {
        let take = ((remaining as f64 * weight / total).round() as usize)
            .clamp(1, remaining - (weights.len() - i - 1));
        groups.push(take);
        remaining -= take;
        total -= weight;
    }
    groups.resize(parents, 0);
    groups
}

pub(super) struct Corpus {
    pub(super) transcripts: [Vec<Session>; 2],
    pub(super) other_files: u64,
    pub(super) other_bytes: u64,
}

pub(super) fn generate(roots: &[SourceRoot; 2], mb: u64) -> Result<Corpus> {
    let mains = sizes(610, mb, [8., 113., 1400., 5600., 18000., 159000., 575000.]);
    let mut children = sizes(7562, mb, [8., 148., 521., 1600., 3500., 22000., 93000.]);
    let codex = sizes(2941, mb, [8., 105., 282., 719., 2400., 19000., 109000.]);
    let attachments = [("txt", 2000, 119000), ("jpg", 750, 68000), ("pdf", 170, 1400000)];
    let attachments_bytes: usize = attachments.iter().map(|&(_, n, b)| count(n, mb) * b).sum();
    let byte_scale = (mb * MB) as f64
        / (mains.iter().chain(&children).chain(&codex).sum::<f64>() + attachments_bytes as f64);
    let families = families(mains.len(), children.len(), mb);
    println!("largest_family={} subagents={}", families[0], children.len());
    let mut corpus = Corpus { transcripts: Default::default(), other_files: 0, other_bytes: 0 };
    let mut rng = text::Rng::new(689);
    // Distribute large children across families independently of directory order.
    for i in (1..children.len()).rev() {
        let j = rng.below(i + 1);
        children.swap(i, j);
    }
    let mut child_sizes = children.into_iter();
    let mut child_index = 0;
    let main_count = mains.len();
    for (i, (size, launches)) in mains.into_iter().zip(families).enumerate() {
        let mut parent = Session::new(&roots[0], i);
        parent.launches = launches;
        parent.first_launch = child_index;
        let target = if i + 1 == main_count && std::env::var_os("BACKUP_SPEED_LARGE").is_some() {
            526 * MB
        } else {
            (size * byte_scale) as u64
        };
        parent.create(target)?;
        let dir = parent.path.with_extension("");
        for _ in 0..launches {
            let mut child = Session::new(&roots[0], main_count + child_index);
            let agent = format!("a{child_index:06}");
            let mut folder = dir.join("subagents");
            if child_index * 3072 % 7562 < 3072 {
                folder.push("workflow");
            }
            child.path = folder.join(format!("agent-{agent}.jsonl"));
            child.agent = Some((parent.id.clone(), agent));
            child.create((child_sizes.next().unwrap() * byte_scale) as u64)?;
            let sidecar = json!({"agentType":"general-purpose","toolUseId":format!("launch-{}",child_index),
                "description":"Inspect the requested module and its tests, then report the files involved and the evidence needed to verify the result."}).to_string();
            fs::write(child.path.with_extension("meta.json"), &sidecar)?;
            corpus.other_files += 1;
            corpus.other_bytes += sidecar.len() as u64;
            corpus.transcripts[0].push(child);
            child_index += 1;
        }
        corpus.transcripts[0].push(parent);
    }
    let parents: Vec<_> = corpus.transcripts[0].iter().filter(|s| s.agent.is_none()).collect();
    for (ext, n, size) in attachments {
        for i in 0..count(n, mb) {
            let dir = parents[i % parents.len()].path.with_extension("").join("tool-results");
            fs::create_dir_all(&dir)?;
            let size = (size as f64 * byte_scale) as usize;
            let bytes =
                if ext == "txt" { rng.text(size, size).into_bytes() } else { rng.bytes(size) };
            fs::write(dir.join(format!("{i}.{ext}")), &bytes)?;
            corpus.other_files += 1;
            corpus.other_bytes += bytes.len() as u64;
        }
    }
    for (i, size) in codex.into_iter().enumerate() {
        let mut session = Session::new(&roots[1], i);
        session.create((size * byte_scale) as u64)?;
        corpus.transcripts[1].push(session);
    }
    Ok(corpus)
}
