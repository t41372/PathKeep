//! Responsibilities: the seeded random source and the text the corpus is made of: prose
//! with a real vocabulary's spread, source files, and command output (test runs, grep,
//! diffs).
//! Not responsible for: where text goes in a record, or how much of it a class gets.

/// A seeded generator (SplitMix64): the same seed writes the same bytes everywhere.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    pub fn range(&mut self, lo: usize, hi: usize) -> usize {
        lo + self.below(hi - lo + 1)
    }

    pub fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len())]
    }

    /// High-entropy bytes, as an image or a signature holds.
    pub fn bytes(&mut self, n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n + 8);
        while out.len() < n {
            out.extend_from_slice(&self.next().to_le_bytes());
        }
        out.truncate(n);
        out
    }

    pub fn hex(&mut self, n: usize) -> String {
        let mut text = hex::encode(self.bytes(n.div_ceil(2)));
        text.truncate(n);
        text
    }

    pub fn uuid(&mut self) -> String {
        let h = self.hex(32);
        format!("{}-{}-4{}-8{}-{}", &h[..8], &h[8..12], &h[13..16], &h[17..20], &h[20..])
    }

    /// English-like text of a random length between `lo` and `hi` bytes.
    pub fn text(&mut self, lo: usize, hi: usize) -> String {
        let n = self.range(lo, hi);
        prose(self, n)
    }

    /// A made-up word no text bank holds.
    pub fn marker(&mut self) -> String {
        const CONSONANTS: &[u8] = b"bcdfghjklmnpqrstvwxz";
        const VOWELS: &[u8] = b"aeiou";
        let mut word = String::from("pk");
        for _ in 0..5 {
            word.push(self.pick(CONSONANTS) as char);
            word.push(self.pick(VOWELS) as char);
        }
        word
    }
}

pub const WORDS: &[&str] = &[
    "the",
    "a",
    "to",
    "of",
    "and",
    "in",
    "is",
    "it",
    "that",
    "for",
    "on",
    "with",
    "as",
    "this",
    "be",
    "not",
    "but",
    "when",
    "we",
    "if",
    "export",
    "row",
    "statement",
    "ledger",
    "reader",
    "archive",
    "session",
    "record",
    "chunk",
    "offset",
    "page",
    "index",
    "query",
    "build",
    "test",
    "fails",
    "passes",
    "runs",
    "writes",
    "reads",
    "returns",
    "keeps",
    "drops",
    "counts",
    "checks",
    "opens",
    "closes",
    "file",
    "folder",
    "path",
    "line",
    "column",
    "value",
    "field",
    "table",
    "error",
    "panic",
    "result",
    "first",
    "last",
    "next",
    "every",
    "each",
    "only",
    "still",
    "again",
    "before",
    "after",
    "because",
    "so",
    "then",
    "now",
    "fix",
    "change",
    "move",
    "rename",
    "split",
    "merge",
    "add",
    "remove",
    "update",
    "handle",
    "parse",
    "encode",
    "decode",
    "small",
    "large",
    "empty",
    "missing",
    "broken",
    "stale",
    "slow",
    "fast",
    "old",
    "new",
    "same",
    "other",
    "whole",
    "cursor",
    "window",
    "budget",
    "owner",
    "branch",
    "commit",
    "review",
    "release",
    "screen",
    "button",
    "list",
    "card",
    "header",
    "total",
    "sum",
    "cutoff",
    "boundary",
    "day",
    "month",
];
pub const IDENTS: &[&str] = &[
    "archive",
    "reader",
    "session",
    "revision",
    "chunk",
    "offset",
    "ledger",
    "statement",
    "row",
    "export",
    "budget",
    "cursor",
    "window",
    "page",
    "index",
    "query",
    "record",
    "source",
    "target",
    "digest",
    "manifest",
    "slice",
    "frame",
    "buffer",
    "state",
    "config",
    "snapshot",
    "owner",
    "family",
    "rank",
    "outline",
    "prompt",
    "reply",
    "turn",
    "usage",
    "model",
    "project",
    "total",
];
pub const TYPES: &[&str] = &[
    "Archive",
    "Reader",
    "Session",
    "Revision",
    "Chunk",
    "Ledger",
    "Statement",
    "Row",
    "Budget",
    "Cursor",
    "Window",
    "Page",
    "Index",
    "Query",
    "Record",
    "Source",
    "Digest",
    "Manifest",
    "Slice",
    "Frame",
    "Buffer",
    "State",
    "Config",
    "Snapshot",
    "Owner",
    "Outline",
    "Turn",
];
pub const VERBS: &[&str] =
    &["read", "write", "open", "close", "parse", "encode", "decode", "check", "count", "merge"];
pub const MODULES: &[&str] =
    &["archive", "reader", "export", "ledger", "search", "capture", "publish", "store", "usage"];
pub const PROJECTS: &[&str] = &["ledger", "tidepool", "notes-site", "relay", "harbor", "quarry"];

/// Made-up words, so text has a vocabulary as wide as real text and compresses about as
/// well: with them the Claude Code-shaped corpus keeps about 0.26 bytes of evidence per
/// source byte, as the measured transcripts did. Each word is consonant-vowel syllables,
/// so none holds "pk" and none can be a marker.
pub fn vocabulary() -> &'static [String] {
    static WORDS: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();
    WORDS.get_or_init(|| {
        const CONSONANTS: &[u8] = b"bcdfghjklmnrstvwz";
        const VOWELS: &[u8] = b"aeiouy";
        let mut r = Rng::new(7);
        (0..6_000)
            .map(|_| {
                let mut word = String::new();
                for _ in 0..r.range(1, 4) {
                    word.push(r.pick(CONSONANTS) as char);
                    word.push(r.pick(VOWELS) as char);
                }
                word
            })
            .collect()
    })
}

/// A word: common ones half the time, the rest from the wide vocabulary with a long
/// tail, as words in real text are spread.
pub fn word(r: &mut Rng) -> &'static str {
    if r.below(2) == 0 {
        return r.pick(WORDS);
    }
    let words = vocabulary();
    let u = (r.next() >> 11) as f64 / (1u64 << 53) as f64;
    &words[(words.len() as f64 * u.powf(2.5)) as usize]
}

/// An identifier as code names things: a common stem, often with a project word.
pub fn ident(r: &mut Rng) -> String {
    let stem = r.pick(IDENTS);
    if r.below(5) < 2 { format!("{stem}_{}", word(r)) } else { stem.to_owned() }
}

pub fn sentence(r: &mut Rng) -> String {
    let n = r.range(6, 16);
    let mut s = String::new();
    for i in 0..n {
        if i > 0 {
            s.push(' ');
        }
        s.push_str(word(r));
    }
    let mut chars = s.chars();
    let first = chars.next().unwrap().to_ascii_uppercase();
    format!("{first}{}.", chars.as_str())
}

/// English-like text of about `bytes` bytes, in paragraphs.
pub fn prose(r: &mut Rng, bytes: usize) -> String {
    let mut out = String::new();
    let mut count = 0;
    while out.len() < bytes {
        if count > 0 {
            out.push_str(if count % 4 == 0 { "\n\n" } else { " " });
        }
        out.push_str(&sentence(r));
        count += 1;
    }
    out
}

pub fn code_line(r: &mut Rng) -> String {
    let pad = "    ".repeat(1 + r.below(2));
    let (a, b, c) = (ident(r), ident(r), ident(r));
    let (ty, n) = (r.pick(TYPES), r.range(2, 4096));
    match r.below(12) {
        0 => format!("{pad}let {a} = self.{b}.get(&{c}).ok_or(Error::Missing(\"{c}\"))?;"),
        1 => format!(
            "{pad}if {a}.len() > {n} {{ return Err(Error::LimitExceeded(\"{b}\".into())); }}"
        ),
        2 => format!("{pad}for {a} in {b}.iter() {{ {c}.push({a}.clone()); }}"),
        3 => format!("{pad}{a}.{}_{b}(&{c})?;", r.pick(VERBS)),
        4 => format!("{pad}// {}", sentence(r)),
        5 => format!("{pad}assert_eq!({a}.{b}.len(), {n});"),
        6 => {
            format!("{pad}let {a}: Vec<{ty}> = {b}.into_iter().filter(|x| x.{c} > {n}).collect();")
        }
        7 => format!("{pad}match {a}.{b} {{ Some({c}) => {c}, None => return Ok(None) }}"),
        8 => format!("{pad}self.{a} = {ty}::new({b}, {n});"),
        9 => format!("{pad}tracing::debug!({a} = %{b}, \"{} {c}\");", r.pick(VERBS)),
        10 => format!("{pad}Ok({ty}::from({a}))"),
        _ => format!("{pad}{a}.insert({b}.{c}.clone(), {n});"),
    }
}

/// One source file of a project; its text depends only on its seed, so reading it twice
/// gives the same lines, as a real file read twice in one session does.
#[derive(Clone)]
pub struct SourceFile {
    pub path: String,
    pub seed: u64,
    pub lines: usize,
}

impl SourceFile {
    pub fn text(&self) -> Vec<String> {
        let mut r = Rng::new(self.seed);
        let mut out = Vec::new();
        for _ in 0..r.range(3, 7) {
            out.push(format!(
                "use crate::{}::{{{}, {}}};",
                r.pick(MODULES),
                r.pick(TYPES),
                r.pick(TYPES)
            ));
        }
        out.push(String::new());
        while out.len() < self.lines {
            out.push(format!("/// {}", sentence(&mut r)));
            let (verb, a, b, ty, ret) =
                (r.pick(VERBS), r.pick(IDENTS), r.pick(IDENTS), r.pick(TYPES), r.pick(TYPES));
            out.push(format!("pub fn {verb}_{a}(&self, {b}: &{ty}) -> Result<{ret}> {{"));
            for _ in 0..r.range(3, 14) {
                out.push(code_line(&mut r));
            }
            out.push("}".into());
            out.push(String::new());
        }
        out.truncate(self.lines);
        out
    }
}

pub struct Project {
    pub name: &'static str,
    pub cwd: String,
    pub files: Vec<SourceFile>,
}

impl Project {
    pub fn new(r: &mut Rng, name: &'static str) -> Self {
        let files = (0..r.range(12, 24))
            .map(|_| SourceFile {
                path: format!("src/{}/{}.rs", r.pick(MODULES), r.pick(IDENTS)),
                seed: r.next(),
                lines: r.range(60, 700),
            })
            .collect();
        Self { name, cwd: format!("/home/dev/{name}"), files }
    }

    pub fn file(&self, r: &mut Rng) -> &SourceFile {
        &self.files[r.below(self.files.len())]
    }
}

pub fn numbered(lines: &[String], first: usize) -> String {
    lines.iter().enumerate().map(|(i, line)| format!("{:>6}\t{line}\n", first + i)).collect()
}

/// `cargo test` output of about `want` bytes.
pub fn test_run(r: &mut Rng, p: &Project, want: usize, extra: Option<&str>) -> String {
    let module = r.pick(MODULES);
    let mut out = format!(
        "   Compiling {name} v0.6.0 ({cwd})\n    Finished `test` profile [unoptimized + debuginfo] target(s) in {}.{:02}s\n     Running unittests src/lib.rs (target/debug/deps/{name}-{})\n\n",
        r.range(1, 40),
        r.below(100),
        r.hex(16),
        name = p.name,
        cwd = p.cwd
    );
    let mut tests = 0;
    while out.len() < want {
        let failed = r.one_in(40);
        out.push_str(&format!(
            "test {module}::{}::tests::{}_{}_{} ... {}\n",
            r.pick(IDENTS),
            r.pick(VERBS),
            r.pick(IDENTS),
            r.pick(IDENTS),
            if failed { "FAILED" } else { "ok" }
        ));
        tests += 1;
    }
    if let Some(extra) = extra {
        out.push_str(&format!(
            "\nthread 'main' panicked at src/{module}/mod.rs:112:9:\nassertion failed ({extra})\n"
        ));
    }
    out.push_str(&format!(
        "\ntest result: ok. {tests} passed; 0 failed; 0 ignored; 0 measured; {} filtered out; finished in 0.{:02}s\n",
        r.range(0, 400),
        r.below(100)
    ));
    out
}

/// `rg -n` output over the project's files.
pub fn grep_run(r: &mut Rng, p: &Project, want: usize) -> String {
    let mut out = String::new();
    while out.len() < want {
        let file = p.file(r).clone();
        let text = file.text();
        for _ in 0..r.range(1, 8) {
            let n = r.below(text.len());
            out.push_str(&format!("{}:{}:{}\n", file.path, n + 1, text[n]));
        }
    }
    out
}

/// `git diff` output.
pub fn diff_run(r: &mut Rng, p: &Project, want: usize) -> String {
    let mut out = String::new();
    while out.len() < want {
        let file = p.file(r).clone();
        let text = file.text();
        let at = r.below(text.len().saturating_sub(8).max(1));
        out.push_str(&format!(
            "diff --git a/{path} b/{path}\nindex {}..{} 100644\n--- a/{path}\n+++ b/{path}\n@@ -{at},7 +{at},8 @@\n",
            r.hex(9),
            r.hex(9),
            path = file.path
        ));
        for (i, line) in text.iter().skip(at).take(7).enumerate() {
            let sign = if i == 3 { "-" } else { " " };
            out.push_str(&format!("{sign}{line}\n"));
        }
        out.push_str(&format!("+{}\n", code_line(r)));
    }
    out
}
