//! Responsibilities: per-record conversation rows shared between publications. A row carries
//! the conversation it belongs to (`chain`, a small number for the conversation's ID in
//! `ah_reader_chain`: the 64-character ID in every row and index made the archive 7% larger)
//! and the versions it is valid for (`born`, `died`);
//! a publication is one version of its conversation (`ah_reader_pub`). A new publication
//! writes only the rows that differ from the version it replaces.
//! Not responsible for: what the rows say (the reducer, `seal_build`), per-conversation rows
//! (summary, members, lines), which stay one set per publication.
//! Failure modes: a reader at one version sees a row of another; a build that never switched
//! leaves rows born or ended at its version; pruning deletes a row a pinned or searched
//! version still reads; a row equal to the current one is written again, or a changed one
//! is not.
//! Tests: versioned_tests.rs (collection, allocation, a conversation without a head),
//! tests/append_parity.rs (appended versus whole files), tests/support/fact_parity.

/// Tables whose rows a publication shares with the version it replaces, with their key
/// columns after `chain` and the columns after the key. `born` and `died` follow the key.
pub(crate) struct Table {
    pub name: &'static str,
    pub key: &'static [&'static str],
    pub values: &'static [&'static str],
}

pub(crate) const TURN: Table = Table {
    name: "ah_chat_turn",
    key: &["source", "ordinal"],
    values: &["last_ordinal", "started", "ended", "footer", "facts"],
};
pub(crate) const RESPONSE: Table = Table {
    name: "ah_chat_response",
    key: &["source", "ordinal"],
    values: &["turn_ordinal", "facts"],
};
pub(crate) const PROMPT: Table = Table {
    name: "ah_chat_prompt",
    key: &["branch", "rank"],
    values: &["source", "ordinal", "visible_rank", "preview"],
};
pub(crate) const ATTACHMENT: Table = Table {
    name: "ah_chat_attachment",
    key: &["source", "display_ordinal", "ordinal", "reference_key"],
    values: &["name", "kind", "reason"],
};
pub(crate) const CALL: Table = Table {
    name: "ah_chat_call",
    key: &["source", "call_id"],
    values: &[
        "name",
        "ordinal",
        "result_ordinal",
        "status",
        "duration",
        "child_ref",
        "description",
        "agent_type",
    ],
};
pub(crate) const ACTIVITY: Table =
    Table { name: "ah_chat_activity", key: &["hour"], values: &["first_ms", "last_ms"] };
pub(crate) const NOTICE: Table = Table {
    name: "ah_chat_notice",
    key: &["source", "display_ordinal", "ordinal"],
    values: &["code", "tone", "at"],
};
pub(crate) const VARIANT: Table = Table {
    name: "ah_chat_variant",
    key: &["source", "ordinal"],
    values: &["id", "parent", "leaf"],
};
pub(crate) const MIRROR: Table =
    Table { name: "ah_chat_mirror", key: &["source", "ordinal"], values: &["original"] };
pub(crate) const EXTRA: Table =
    Table { name: "ah_chat_extra", key: &["source", "ordinal"], values: &[] };
pub(crate) const OPERATION: Table =
    Table { name: "ah_chat_operation", key: &["source", "ordinal"], values: &["facts"] };

pub(crate) const TABLES: [&Table; 11] = [
    &TURN,
    &RESPONSE,
    &PROMPT,
    &ATTACHMENT,
    &CALL,
    &ACTIVITY,
    &NOTICE,
    &VARIANT,
    &MIRROR,
    &EXTRA,
    &OPERATION,
];

/// Reader baseline 1007: the tables above replace their per-publication forms.
pub(crate) fn schema() -> Vec<String> {
    let types = |column: &str| match column {
        "source" | "branch" | "reference_key" | "call_id" | "facts" | "preview" | "code"
        | "tone" | "id" => "TEXT NOT NULL",
        "name" | "kind" | "reason" | "status" | "child_ref" | "description" | "agent_type"
        | "parent" => "TEXT",
        "started" | "ended" | "result_ordinal" | "duration" | "at" => "INTEGER",
        _ => "INTEGER NOT NULL",
    };
    let mut sql = Vec::new();
    for table in TABLES {
        sql.push(format!("DROP TABLE {}", table.name));
        let columns = table
            .key
            .iter()
            .map(|c| format!("{c} {}", types(c)))
            .chain(["born INTEGER NOT NULL".into(), "died INTEGER".into()])
            .chain(table.values.iter().map(|c| {
                // A call's ordinal is unknown until the call record is read.
                let ty = if table.name == "ah_chat_call" && *c == "ordinal" {
                    "INTEGER"
                } else {
                    types(c)
                };
                format!("{c} {ty}")
            }))
            .collect::<Vec<_>>()
            .join(",");
        sql.push(format!(
            "CREATE TABLE {}(chain INTEGER NOT NULL,{columns},PRIMARY KEY(chain,{},born))",
            table.name,
            table.key.join(",")
        ));
        // Pruning finds the rows that stopped being current.
        sql.push(format!(
            "CREATE INDEX {}_died ON {}(chain,died) WHERE died IS NOT NULL",
            table.name, table.name
        ));
    }
    sql.extend(
        [
            "CREATE INDEX ah_chat_prompt_address ON ah_chat_prompt(chain,branch,source,ordinal)",
            "CREATE INDEX ah_chat_call_position ON ah_chat_call(chain,source,ordinal)",
            "CREATE INDEX ah_chat_called_child ON ah_chat_call(chain,child_ref) WHERE child_ref IS NOT NULL",
            "CREATE INDEX ah_chat_launch ON ah_chat_call(chain,call_id)",
            "CREATE INDEX ah_chat_variant_siblings ON ah_chat_variant(chain,source,parent,ordinal)",
            // Which conversation and version a publication is, for as long as anything can
            // read it; and the next version each conversation hands out.
            "CREATE TABLE ah_reader_pub(publication TEXT PRIMARY KEY,chain INTEGER NOT NULL,version INTEGER NOT NULL,served INTEGER NOT NULL DEFAULT 0)",
            "CREATE INDEX ah_reader_pub_chain ON ah_reader_pub(chain,version)",
            "CREATE TABLE ah_reader_chain(conversation TEXT PRIMARY KEY,id INTEGER NOT NULL UNIQUE,next INTEGER NOT NULL)",
        ]
        .map(str::to_owned),
    );
    sql
}

/// One version of a conversation: the rows a publication reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pin {
    pub chain: i64,
    pub version: i64,
}

impl Pin {
    /// The publication's conversation and version; none once it was pruned.
    pub(crate) fn of(
        tx: &vault_store::Session<'_>,
        publication: &str,
    ) -> vault_store::Result<Option<Self>> {
        use vault_store::OptionalRow;
        tx.query_one(
            "SELECT chain,version FROM ah_reader_pub WHERE publication=?1",
            [publication],
            |r| Ok(Self { chain: r.get(0)?, version: r.get(1)? }),
        )
        .optional()
    }
}

/// `alias`'s rows visible at the version bound to `?{chain}` and `?{version}`.
pub(crate) fn visible(alias: &str, chain: usize, version: usize) -> String {
    format!(
        "{alias}.chain=?{chain} AND {alias}.born<=?{version} AND ({alias}.died IS NULL OR {alias}.died>?{version})"
    )
}

/// The version a conversation's head serves, if it has one.
pub(crate) fn head(
    tx: &vault_store::Session<'_>,
    conversation: &str,
) -> vault_store::Result<Option<Pin>> {
    use vault_store::OptionalRow;
    tx.query_one(
        "SELECT p.chain,p.version FROM ah_reader_head h JOIN ah_reader_pub p ON p.publication=h.publication WHERE h.conversation=?1",
        [conversation],
        |r| Ok(Pin { chain: r.get(0)?, version: r.get(1)? }),
    )
    .optional()
}

/// A new version of `conversation` for `publication`. A version past the head with no build
/// left, that never served, is a build that never switched; its rows and the ends it wrote come
/// out first, or the new version would read those ends as its own. One that served stays: a
/// reader may hold it while the conversation has no head.
pub(crate) fn allocate(
    tx: &vault_store::Session<'_>,
    publication: &str,
    conversation: &str,
) -> vault_store::Result<Pin> {
    use vault_store::OptionalRow;
    let found = tx
        .query_one(
            "SELECT id,next FROM ah_reader_chain WHERE conversation=?1",
            [conversation],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
        )
        .optional()?;
    let (chain, next) = match found {
        Some(found) => found,
        None => {
            let id = tx
                .query("SELECT id FROM ah_reader_chain ORDER BY id DESC LIMIT 1", (), |r| {
                    Ok(r.get::<i64>(0)?)
                })?
                .pop()
                .map_or(1, |last| last + 1);
            tx.execute(
                "INSERT INTO ah_reader_chain(conversation,id,next) VALUES(?1,?2,1)",
                vault_store::params![conversation, id],
            )?;
            (id, 1)
        }
    };
    let head = head(tx, conversation)?.map_or(0, |pin| pin.version);
    let stale = tx.query(
        "SELECT p.publication,p.version FROM ah_reader_pub p WHERE p.chain=?1 AND p.version>?2
         AND p.served=0 AND NOT EXISTS(SELECT 1 FROM ah_reader_build b WHERE b.publication=p.publication)",
        vault_store::params![chain, head],
        |r| Ok((r.get::<String>(0)?, r.get::<i64>(1)?)),
    )?;
    for (publication, version) in stale {
        undo(tx, chain, version)?;
        tx.execute("DELETE FROM ah_reader_pub WHERE publication=?1", [publication.as_str()])?;
    }
    let version = next.max(head + 1);
    tx.execute(
        "UPDATE ah_reader_chain SET next=?2 WHERE id=?1",
        vault_store::params![chain, version + 1],
    )?;
    tx.execute(
        "INSERT INTO ah_reader_pub(publication,chain,version) VALUES(?1,?2,?3)",
        vault_store::params![publication, chain, version],
    )?;
    Ok(Pin { chain, version })
}

/// Removes what a version that never became current wrote: its rows, and the ends it set on
/// the rows it replaced.
pub(crate) fn undo(
    tx: &vault_store::Session<'_>,
    chain: i64,
    version: i64,
) -> vault_store::Result<()> {
    for table in TABLES {
        tx.execute(
            &format!("DELETE FROM {} WHERE chain=?1 AND born=?2", table.name),
            vault_store::params![chain, version],
        )?;
        tx.execute(
            &format!("UPDATE {} SET died=NULL WHERE chain=?1 AND died=?2", table.name),
            vault_store::params![chain, version],
        )?;
    }
    Ok(())
}

/// Collects a retired publication's version, a batch at a time: a version that served gives
/// up the rows no other listed version reads; one that never did is undone. Returns whether
/// rows may remain; the version is unlisted once none do.
pub(crate) fn collect(
    tx: &vault_store::Session<'_>,
    publication: &str,
    batch: usize,
) -> vault_store::Result<bool> {
    use vault_store::OptionalRow;
    let Some((chain, version, served)) = tx
        .query_one(
            "SELECT chain,version,served FROM ah_reader_pub WHERE publication=?1",
            [publication],
            |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?, r.get::<i64>(2)? != 0)),
        )
        .optional()?
    else {
        return Ok(false);
    };
    if served {
        if prune(tx, chain, publication, version, batch)? {
            return Ok(true);
        }
    } else {
        undo(tx, chain, version)?;
    }
    tx.execute("DELETE FROM ah_reader_pub WHERE publication=?1", [publication])?;
    Ok(false)
}

/// Deletes, in batches, the rows of `chain` that `version` reads and no other listed version
/// that served or is being built does (one that never served is undone, and protects nothing). The versions
/// that read a row are one unbroken run, so only the nearest such version on each side needs
/// checking, and every row the query returns goes: each batch makes progress. Returns whether
/// rows may remain.
fn prune(
    tx: &vault_store::Session<'_>,
    chain: i64,
    leaving: &str,
    version: i64,
    batch: usize,
) -> vault_store::Result<bool> {
    // A build in progress reads its base's rows too; collection does not run beside one, but
    // nothing it shares with its base may go if it ever does.
    let others = tx.query(
        "SELECT version FROM ah_reader_pub p WHERE chain=?1 AND publication<>?2 AND (served=1
         OR EXISTS(SELECT 1 FROM ah_reader_build b WHERE b.publication=p.publication))",
        vault_store::params![chain, leaving],
        |r| Ok(r.get::<i64>(0)?),
    )?;
    let below = others.iter().copied().filter(|v| *v < version).max().unwrap_or(i64::MIN);
    let above = others.iter().copied().filter(|v| *v > version).min();
    let mut left = batch;
    for table in TABLES {
        let t = table.name;
        let rows = match above {
            // The newer version reads every row still current, and those it ended itself.
            Some(above) => tx.query(
                &format!(
                    "SELECT rowid FROM {t} INDEXED BY {t}_died WHERE chain=?1 AND died IS NOT NULL
                     AND died>?2 AND died<=?3 AND born<=?2 AND born>?4 LIMIT ?5"
                ),
                vault_store::params![chain, version, above, below, left as i64],
                |r| Ok(r.get::<i64>(0)?),
            )?,
            None => tx.query(
                &format!(
                    "SELECT rowid FROM {t} WHERE chain=?1 AND born<=?2 AND born>?3
                     AND (died IS NULL OR died>?2) LIMIT ?4"
                ),
                vault_store::params![chain, version, below, left as i64],
                |r| Ok(r.get::<i64>(0)?),
            )?,
        };
        let mut delete = tx.prepare(&format!("DELETE FROM {t} WHERE rowid=?1"))?;
        for rowid in &rows {
            delete.execute([*rowid])?;
        }
        left -= rows.len();
        if left == 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

type Digest = [u8; 16];

fn encode(values: &[vault_store::Value], out: &mut Vec<u8>) {
    use vault_store::Value;
    for value in values {
        match value {
            Value::Null => out.push(0),
            Value::Integer(n) => {
                out.push(1);
                out.extend(n.to_le_bytes());
            }
            Value::Real(f) => {
                out.push(2);
                out.extend(f.to_bits().to_le_bytes());
            }
            Value::Text(s) => {
                out.push(3);
                out.extend((s.len() as u64).to_le_bytes());
                out.extend(s.as_bytes());
            }
            Value::Blob(b) => {
                out.push(4);
                out.extend((b.len() as u64).to_le_bytes());
                out.extend(b);
            }
        }
    }
}

fn digest(values: &[vault_store::Value]) -> Digest {
    use sha2::{Digest as _, Sha256};
    let mut bytes = Vec::new();
    encode(values, &mut bytes);
    Sha256::digest(&bytes)[..16].try_into().expect("16 of 32 bytes")
}

/// What a row of the new version does to the shared table.
#[derive(Clone, Copy)]
pub(crate) enum Change {
    Insert,
    /// Inserts it and ends the row of the version replaced with that rowid.
    Replace(i64),
}

/// The rows a new version writes, against the version it replaces. Rows prepared before the
/// build exists are compared inside its transaction, so the version is read at the first use.
pub(crate) struct Writer {
    publication: String,
    new: Pin,
    base: Option<i64>,
    resolved: bool,
    owned: &'static [&'static Table],
    /// Per table, the base version's rows: key -> (rowid, digest of the values).
    current:
        std::collections::HashMap<&'static str, std::collections::HashMap<Vec<u8>, (i64, Digest)>>,
    seen: std::collections::HashMap<&'static str, std::collections::HashSet<Vec<u8>>>,
}

impl Writer {
    /// `owned` are the tables this writer produces in full; finishing ends every row of
    /// them the new version did not produce again.
    pub(crate) fn new(publication: &str, owned: &'static [&'static Table]) -> Self {
        Self {
            publication: publication.to_owned(),
            new: Pin { chain: 0, version: 0 },
            base: None,
            resolved: false,
            owned,
            current: Default::default(),
            seen: Default::default(),
        }
    }

    /// The publication's version, and the newest older version that served.
    fn resolve(&mut self, tx: &vault_store::Session<'_>) -> vault_store::Result<()> {
        if self.resolved {
            return Ok(());
        }
        self.new = Pin::of(tx, &self.publication)?.ok_or_else(|| {
            vault_store::Error::Operation(
                format!("publication {} has no version", self.publication).into(),
            )
        })?;
        // The head, or while the conversation has none, the newest version a reader still
        // holds: rows it reads stay current instead of being written again beside it.
        self.base = tx
            .query(
                "SELECT max(version) FROM ah_reader_pub WHERE chain=?1 AND served=1 AND version<?2",
                vault_store::params![self.new.chain, self.new.version],
                |r| Ok(r.get::<Option<i64>>(0)?),
            )?
            .pop()
            .flatten();
        self.resolved = true;
        Ok(())
    }

    /// Reads the base version's rows of every owned table, so rows can be compared as they
    /// are produced (`classify`), outside any write transaction.
    pub(crate) fn preload(&mut self, tx: &vault_store::Session<'_>) -> vault_store::Result<()> {
        for table in self.owned {
            self.load(tx, table)?;
        }
        Ok(())
    }

    fn load(
        &mut self,
        tx: &vault_store::Session<'_>,
        table: &'static Table,
    ) -> vault_store::Result<()> {
        self.resolve(tx)?;
        if self.current.contains_key(table.name) {
            return Ok(());
        }
        let mut rows = std::collections::HashMap::new();
        if let Some(base) = self.base {
            let keys = table.key.len();
            let columns =
                table.key.iter().chain(table.values).copied().collect::<Vec<_>>().join(",");
            tx.for_each(
                // The rows still current, not those visible at the base: when a newer version
                // was collected while the base stayed held, rows it ended are visible at the
                // base but no longer current, and a new version must write them again.
                &format!(
                    "SELECT rowid,{columns} FROM {} t WHERE t.chain=?1 AND t.born<=?2 AND t.died IS NULL",
                    table.name
                ),
                vault_store::params![self.new.chain, base],
                |r| {
                    let mut values = Vec::with_capacity(keys + table.values.len());
                    for index in 0..keys + table.values.len() {
                        values.push(r.get_value(index + 1)?);
                    }
                    let mut key = Vec::new();
                    encode(&values[..keys], &mut key);
                    rows.insert(key, (r.get::<i64>(0)?, digest(&values[keys..])));
                    Ok(())
                },
            )?;
        }
        self.current.insert(table.name, rows);
        Ok(())
    }

    /// What a produced row does, against the loaded base version; None when it is unchanged.
    pub(crate) fn classify(
        &mut self,
        table: &'static Table,
        key: &[vault_store::Value],
        values: &[vault_store::Value],
    ) -> vault_store::Result<Option<Change>> {
        let mut encoded = Vec::new();
        encode(key, &mut encoded);
        let current = self.current.get(table.name).ok_or_else(|| {
            vault_store::Error::Operation(format!("{} compared before loading", table.name).into())
        })?;
        let change = match current.get(&encoded) {
            Some((_, old)) if *old == digest(values) => None,
            Some((rowid, _)) => Some(Change::Replace(*rowid)),
            None => Some(Change::Insert),
        };
        if !self.seen.entry(table.name).or_default().insert(encoded) {
            return Err(vault_store::Error::Operation(
                format!("{} row written twice in one version", table.name).into(),
            ));
        }
        Ok(change)
    }

    /// Writes classified rows: each inserted at the new version, ending the row it replaces.
    pub(crate) fn apply(
        &self,
        tx: &vault_store::Session<'_>,
        table: &'static Table,
        rows: Vec<(Change, Vec<vault_store::Value>, Vec<vault_store::Value>)>,
    ) -> vault_store::Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        let columns = table.key.iter().chain(table.values).copied().collect::<Vec<_>>();
        let marks = (0..columns.len() + 2).map(|i| format!("?{}", i + 1)).collect::<Vec<_>>();
        let mut insert = tx.prepare(&format!(
            "INSERT INTO {}(chain,born,{}) VALUES({})",
            table.name,
            columns.join(","),
            marks.join(",")
        ))?;
        let mut end = tx.prepare(&format!("UPDATE {} SET died=?1 WHERE rowid=?2", table.name))?;
        for (change, key, values) in rows {
            if let Change::Replace(rowid) = change {
                end.execute(vault_store::params![self.new.version, rowid])?;
            }
            let mut params = vec![
                vault_store::Value::Integer(self.new.chain),
                vault_store::Value::Integer(self.new.version),
            ];
            params.extend(key);
            params.extend(values);
            insert.execute(params)?;
        }
        Ok(())
    }

    /// Compares and writes rows in one go, inside the transaction that writes them.
    pub(crate) fn write(
        &mut self,
        tx: &vault_store::Session<'_>,
        table: &'static Table,
        rows: Vec<(Vec<vault_store::Value>, Vec<vault_store::Value>)>,
    ) -> vault_store::Result<()> {
        self.load(tx, table)?;
        let mut changed = Vec::new();
        for (key, values) in rows {
            if let Some(change) = self.classify(table, &key, &values)? {
                changed.push((change, key, values));
            }
        }
        self.apply(tx, table, changed)
    }

    /// Ends every row of the owned tables the new version did not produce again.
    pub(crate) fn finish(&mut self, tx: &vault_store::Session<'_>) -> vault_store::Result<()> {
        for table in self.owned {
            self.load(tx, table)?;
            let seen = self.seen.get(table.name);
            let mut end =
                tx.prepare(&format!("UPDATE {} SET died=?1 WHERE rowid=?2", table.name))?;
            for (key, (rowid, _)) in &self.current[table.name] {
                if seen.is_none_or(|seen| !seen.contains(key)) {
                    end.execute(vault_store::params![self.new.version, *rowid])?;
                }
            }
        }
        Ok(())
    }
}

/// `alias`'s rows visible at the version of the `ah_reader_pub` row joined as `pv`.
pub(crate) fn at(alias: &str, pv: &str) -> String {
    format!(
        "{alias}.chain={pv}.chain AND {alias}.born<={pv}.version AND ({alias}.died IS NULL OR {alias}.died>{pv}.version)"
    )
}

#[cfg(test)]
#[path = "versioned_tests.rs"]
mod tests;
