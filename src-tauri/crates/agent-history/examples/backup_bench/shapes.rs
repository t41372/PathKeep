//! Deterministic stress cases for estimating the separate byte and file costs.
use super::{corpus::Corpus, *};

pub fn generate(roots: &[SourceRoot; 2], shape: &str, mb: u64) -> Result<Corpus> {
    let mut c = Corpus { transcripts: Default::default(), other_files: 0, other_bytes: 0 };
    if shape == "codex-real" {
        c.transcripts[1] = super::rollouts::generate(&roots[1], mb)?;
        for file in fs::read_dir(roots[1].root.join("images"))? {
            c.other_files += 1;
            c.other_bytes += file?.metadata()?.len();
        }
        return Ok(c);
    }
    if shape == "codex" {
        // One tenth of the requested rollout count, targeting 1.37 MB decoded per file.
        for i in 0..300 {
            let mut session = Session::new(&roots[1], i);
            fs::create_dir_all(session.path.parent().unwrap())?;
            let mut plain = Vec::new();
            let target = if i % 10 == 0 { 8_300_000 } else { 595_000 };
            while plain.len() < target {
                session.turn(&mut plain)?;
            }
            fs::write(&session.path, zstd::encode_all(plain.as_slice(), 3)?)?;
            c.transcripts[1].push(session);
        }
        return Ok(c);
    }
    let (mains, children, attachments, main_bytes, child_bytes) = match shape {
        "family" => (5, 1638, 1175, 2_000_000, 315_000),
        "flat" => (64, 0, 786, 8_750_000, 0),
        _ => return Err("unrecognized synthetic shape".into()),
    };
    let mut rng = text::Rng::new(5189);
    for i in 0..mains {
        let mut parent = Session::new(&roots[0], i);
        parent.first_launch = i * children / mains;
        parent.launches = (i + 1) * children / mains - parent.first_launch;
        parent.create(main_bytes)?;
        let dir = parent.path.with_extension("");
        for j in parent.first_launch..parent.first_launch + parent.launches {
            let mut child = Session::new(&roots[0], mains + j);
            let agent = format!("a{j:06}");
            child.agent = Some((parent.id.clone(), agent.clone()));
            child.path = dir.join("subagents").join(format!("agent-{agent}.jsonl"));
            child.create(child_bytes)?;
            let sidecar = json!({"toolUseId":format!("launch-{j}"),"agentType":"general-purpose"})
                .to_string();
            fs::write(child.path.with_extension("meta.json"), &sidecar)?;
            c.other_files += 1;
            c.other_bytes += sidecar.len() as u64;
            c.transcripts[0].push(child);
        }
        let attach = dir.join("tool-results");
        fs::create_dir_all(&attach)?;
        for j in i * attachments / mains..(i + 1) * attachments / mains {
            let body = rng.text(97_000, 97_000);
            fs::write(attach.join(format!("{j}.txt")), &body)?;
            c.other_files += 1;
            c.other_bytes += body.len() as u64;
        }
        c.transcripts[0].push(parent);
    }
    Ok(c)
}
