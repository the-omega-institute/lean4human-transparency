use crate::{merkle::*, policy};
use anyhow::{Context, Result, ensure};
use chrono::{SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{fs, path::Path};
use tokio::sync::watch;

pub struct Ledger {
    db: Connection,
    committed: watch::Sender<Checkpoint>,
}

// verus-boundary a550cfd6ef4c458763a0532d5a8448250e6c01121d06da03e7450e987c72415b Read signed SQLite integers and reject negative counts before exposing unsigned indices.
fn number(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(idx)?;
    u64::try_from(value).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(idx, value))
}

// verus-boundary b6231fe6d3e1c3f85378864c6c102f5b8a38ceb6b2bf3259ebb9be0995737ac5 Compose RFC 9162 digests from complete SQLite nodes for a requested interval.
fn subtree(db: &Connection, start: u64, n: u64) -> Result<String> {
    if n == 0 {
        return Ok(empty());
    }
    if n.is_power_of_two() {
        return Ok(db.query_row(
            "SELECT hash FROM nodes WHERE start=? AND count=?",
            params![i64::try_from(start)?, i64::try_from(n)?],
            |r| r.get(0),
        )?);
    }
    let left = n.next_power_of_two() / 2;
    branch(
        &subtree(db, start, left)?,
        &subtree(db, start + left, n - left)?,
    )
    .context("invalid stored hash")
}

// Complete aligned subtrees are immutable. On reopen reconstruct their
// hashes and compare, never repair over divergent persistent evidence.
// verus-boundary 0c39630011143550e83faac0823a1b5e972322c1f2e95650ea9626d7a16c626b Compare or insert aligned hashes in SQLite using the leaf and branch codecs.
fn carry(db: &Connection, mut index: u64, entry: &str, write: bool) -> Result<u64> {
    let mut width = 1;
    let mut hash = leaf(entry);
    let mut nodes = 0;
    loop {
        if write {
            db.execute(
                "INSERT INTO nodes VALUES(?,?,?)",
                params![i64::try_from(index)?, i64::try_from(width)?, hash],
            )?;
        } else {
            ensure!(subtree(db, index, width)? == hash, "corrupt tree")
        }
        nodes += 1;
        if index & width == 0 {
            break;
        }
        index -= width;
        hash = branch(&subtree(db, index, width)?, &hash).context("invalid subtree")?;
        width *= 2;
    }
    Ok(nodes)
}

// verus-boundary 2cabd3b31e19d4e1877632e1eaa76bf166c3027352fcd8dbf7cb6f65af78ceee Read SQLite sibling subtrees in RFC 9162 proof order for a range checked by policy.
fn proof_path(db: &Connection, index: u64, size: u64, prefix: bool) -> Result<Vec<String>> {
    let mut hashes = vec![];
    let (mut start, mut count) = (0, size);
    while count > 0 {
        if prefix && index == start + count - 1 {
            if start > 0 {
                hashes.push(subtree(db, start, count)?)
            }
            break;
        }
        if count == 1 {
            break;
        }
        let left = count.next_power_of_two() / 2;
        if index < start + left {
            hashes.push(subtree(db, start + left, count - left)?);
            count = left;
        } else {
            hashes.push(subtree(db, start, left)?);
            start += left;
            count -= left
        }
    }
    hashes.reverse();
    Ok(hashes)
}

// verus-boundary 7d3942086225ade84594a8ba8d2bae16f0095856747d95f75700ccdbe8375829 Insert the computed SHA-256 root under its immutable SQLite checkpoint size.
fn seal(db: &Connection, size: u64) -> Result<Checkpoint> {
    let root = subtree(db, 0, size)?;
    db.execute(
        "INSERT INTO checkpoints VALUES(?,?)",
        params![i64::try_from(size)?, root],
    )?;
    Ok(Checkpoint { size, root })
}

// verus-boundary 58ae4ce2cbd6cd82afe57f0a19193358fd9c3603770a0c2f42ba625de017df70 Read a SQLite checkpoint at the selected size or the latest committed size.
fn read_checkpoint(db: &Connection, size: Option<u64>) -> Result<Checkpoint> {
    Ok(db.query_row("SELECT size,root FROM checkpoints WHERE size=coalesce(?,(SELECT max(size) FROM checkpoints))",
        [size.map(i64::try_from).transpose()?], |r|Ok(Checkpoint{size:number(r,0)?,root:r.get(1)?}))?)
}

impl Ledger {
    // verus-boundary 25be3f1dc7c32dbeb04d750e222248e46c6b69d103fbe017c1910c5ae60a75e3 Return the latest immutable SQLite entry within a binary ID interval for the scoped sink.
    pub(crate) fn latest_in(&self, lower: &str, upper: &str) -> Result<Option<(String, String)>> {
        Ok(self
            .db
            .query_row(
                "SELECT id,entry FROM entries WHERE id >= ?1 AND id < ?2 ORDER BY idx DESC LIMIT 1",
                [lower, upper],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    // verus-boundary 62db6c8c1f0db3a89a2292f047192992d046d9091cacdf7cdfe2555b7c07605a Open the SQLite file and initialize tables and triggers inside the audit transaction.
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        let file = dir.join("log.sqlite");
        let fresh = !file.try_exists()?;
        let db = Connection::open(file)?;
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA busy_timeout=5000; PRAGMA recursive_triggers=ON; BEGIN IMMEDIATE")?;
        if fresh {
            db.execute_batch("CREATE TABLE entries(idx INTEGER PRIMARY KEY,id TEXT UNIQUE NOT NULL,entry TEXT NOT NULL) STRICT;
            CREATE TABLE nodes(start INTEGER,count INTEGER,hash TEXT NOT NULL,PRIMARY KEY(start,count)) STRICT;
            CREATE TABLE checkpoints(size INTEGER PRIMARY KEY,root TEXT NOT NULL) STRICT;")?;
            for table in ["entries", "nodes", "checkpoints"] {
                for op in ["update", "delete"] {
                    db.execute_batch(&format!("CREATE TRIGGER {table}_{op} BEFORE {op} ON {table} BEGIN SELECT RAISE(ABORT,'immutable'); END"))?;
                }
            }
            seal(&db, 0)?;
        }
        let committed = watch::Sender::new(read_checkpoint(&db, None)?);
        let log = Self { db, committed };
        log.audit()?;
        log.db.execute_batch("COMMIT")?;
        Ok(log)
    }

    // verus-boundary d61e1c55d4174e4f7a181d65ed1a47563fff61c16e3dc6971b049da016221aca Replay SQLite entries and compare each reconstructed subtree and checkpoint with stored hashes.
    fn audit(&self) -> Result<()> {
        let size = self.checkpoint(None)?.size;
        let mut nodes = 0;
        for n in 0..=size {
            if n > 0 {
                let (entry, id): (String, String) = self.db.query_row(
                    "SELECT entry,id FROM entries WHERE idx=?",
                    [i64::try_from(n - 1)?],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                ensure!(
                    serde_json::from_str::<Value>(&entry)?["id"] == id,
                    "corrupt event ID"
                );
                nodes += carry(&self.db, n - 1, &entry, false)?;
            }
            let c = self.checkpoint(Some(n))?;
            ensure!(
                valid_checkpoint(&c) && subtree(&self.db, 0, n)? == c.root,
                "corrupt checkpoint"
            );
        }
        for (table, count) in [
            ("entries", size),
            ("nodes", nodes),
            ("checkpoints", size + 1),
        ] {
            let actual: u64 =
                self.db
                    .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| {
                        number(r, 0)
                    })?;
            ensure!(actual == count, "extra records");
        }
        Ok(())
    }

    // verus-boundary b50c98879c054e2fea25d5d7ddeecbce10c6f86cd7183010284e7cb52373f361 Apply the verified append decision to one immediate SQLite transaction including all new hashes.
    pub fn append(&mut self, id: &str, data: &Value) -> Result<u64> {
        ensure!(!id.is_empty(), "missing event ID");
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let prior: Option<(u64, String)> = tx
            .query_row("SELECT idx,entry FROM entries WHERE id=?", [id], |r| {
                Ok((number(r, 0)?, r.get(1)?))
            })
            .optional()?;
        let same = match &prior {
            Some((_, entry)) => serde_json::from_str::<Value>(entry)?["data"] == *data,
            None => false,
        };
        if !policy::append(prior.is_some(), same).context("event identity conflict")? {
            return Ok(prior.context("missing previous event")?.0);
        }
        let index: u64 = tx.query_row("SELECT max(size) FROM checkpoints", [], |r| number(r, 0))?;
        let entry=json!({"id":id,"recordedAt":Utc::now().to_rfc3339_opts(SecondsFormat::Millis,true),"data":data}).to_string();
        tx.execute(
            "INSERT INTO entries VALUES(?,?,?)",
            params![i64::try_from(index)?, id, entry],
        )?;
        carry(&tx, index, &entry, true)?;
        let checkpoint = seal(&tx, index + 1)?;
        tx.commit()?;
        self.committed.send_replace(checkpoint);
        Ok(index)
    }

    // verus-boundary 8b027587b3ff66e1caa25c44eb6386c052640e45c089f4d76bc0607af499306a Subscribe to the last committed checkpoint through Tokio watch.
    pub fn subscribe(&self) -> watch::Receiver<Checkpoint> {
        self.committed.subscribe()
    }

    // verus-boundary 22f19c62530a6353676cdb99d48d34e5be837a46535567b23d5d4a3d27bb1f8f Decode the requested or maximum SQLite size and its matching digest.
    pub fn checkpoint(&self, size: Option<u64>) -> Result<Checkpoint> {
        read_checkpoint(&self.db, size)
    }

    // verus-boundary ee9d5990f8a646a6b5c40498ebdb299c83e16ad99ba2ae50b4dab292e0c3e92e Use the verified page bounds in SQLite and serialize a descending JSON page.
    pub fn entries(&self, before: u64, limit: u64, q: &str) -> Result<Value> {
        ensure!(
            policy::page(limit, q.encode_utf16().count(), q.contains('\0'), before),
            "invalid page"
        );
        let mut stmt=self.db.prepare("SELECT idx,entry FROM entries WHERE idx<? AND (?='' OR instr(lower(entry),lower(?))>0) ORDER BY idx DESC LIMIT ?")?;
        let mut rows = stmt
            .query_map(
                params![i64::try_from(before)?, q, q, i64::try_from(limit + 1)?],
                |row| Ok(json!({"index":number(row,0)?,"entry":row.get::<_,String>(1)?})),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let next = if rows.len() as u64 > limit {
            rows.pop();
            rows.last().map(|r| &r["index"])
        } else {
            None
        };
        Ok(json!({"entries":rows,"nextBefore":next}))
    }

    // verus-boundary 935a9c39da6a7ba917fe006a4219e1bf0b2a9a4f180565ba772b03acc61b471f Query SQLite under verified snapshot bounds and encode a fixed-prefix JSON page.
    pub fn snapshot(&self, size: u64, start: u64, limit: u64) -> Result<Value> {
        ensure!(
            policy::snapshot(start, size, self.checkpoint(None)?.size, limit),
            "invalid snapshot"
        );
        let mut stmt = self.db.prepare(
            "SELECT idx,entry FROM entries WHERE idx>=? AND idx<? ORDER BY idx ASC LIMIT ?",
        )?;
        let rows = stmt
            .query_map(
                params![
                    i64::try_from(start)?,
                    i64::try_from(size)?,
                    i64::try_from(limit)?
                ],
                |r| Ok(json!({"index":number(r,0)?,"entry":r.get::<_,String>(1)?})),
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let after = start + rows.len() as u64;
        ensure!(after == size || after == start + limit, "incomplete page");
        Ok(
            json!({"checkpoint":self.checkpoint(Some(size))?,"entries":rows,"nextStart":(after<size).then_some(after)}),
        )
    }

    // verus-boundary 5d616942cd59788ce71e6267581d49bd838acd45f14a3f62050faf125b648aa7 Fetch the original entry and SQLite proof after the verified inclusion range check.
    pub fn inclusion(&self, index: u64, size: u64) -> Result<Proof> {
        ensure!(
            policy::range(index, size, self.checkpoint(None)?.size, false),
            "unknown leaf"
        );
        Ok(Proof::Inclusion {
            checkpoint: self.checkpoint(Some(size))?,
            index,
            entry: self.db.query_row(
                "SELECT entry FROM entries WHERE idx=?",
                [i64::try_from(index)?],
                |r| r.get(0),
            )?,
            path: proof_path(&self.db, index, size, false)?,
        })
    }

    // verus-boundary 913a2f6a16c69ae5a845230272b47b270a5bb19a51c8ed26f8d505d012b3fbeb Read the two SQLite checkpoints and prefix proof after the verified consistency range check.
    pub fn consistency(&self, from: u64, size: u64) -> Result<Proof> {
        ensure!(
            policy::range(from, size, self.checkpoint(None)?.size, true),
            "unknown prefix"
        );
        Ok(Proof::Consistency {
            previous: self.checkpoint(Some(from))?,
            checkpoint: self.checkpoint(Some(size))?,
            path: if from == 0 {
                vec![]
            } else {
                proof_path(&self.db, from - 1, size, true)?
            },
        })
    }
}
