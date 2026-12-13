//! RFC 9162 proof verification, also compiled by the browser.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub size: u64,
    pub root: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Proof {
    Inclusion {
        checkpoint: Checkpoint,
        index: u64,
        entry: String,
        path: Vec<String>,
    },
    Consistency {
        previous: Checkpoint,
        checkpoint: Checkpoint,
        path: Vec<String>,
    },
}

// verus-boundary 16c61f8c9d34a364ecc3911700d9df7314fadf7c2aea0c9c510cbb24c0800689 Encode the SHA-256 empty message digest for an empty RFC 9162 tree.
pub fn empty() -> String {
    hex::encode(Sha256::digest([]))
}

// verus-boundary b95e99d06c6771bce0543db889afee5619a4f70f5c1193245399703cf49dde1b Use SHA-256 with the RFC 9162 zero domain separator on the exact UTF-8 entry bytes.
pub fn leaf(entry: &str) -> String {
    hex::encode(
        Sha256::new()
            .chain_update([0])
            .chain_update(entry.as_bytes())
            .finalize(),
    )
}

// verus-boundary 22c402a78732a1eb96af2447b1868207a3d2ec97119f8a572109a29d28fd2fa2 Decode validated child hashes and hash their bytes under the RFC 9162 branch separator.
pub fn branch(left: &str, right: &str) -> Option<String> {
    let mut hash = Sha256::new().chain_update([1]);
    for child in [left, right] {
        if !valid_hash(child) {
            return None;
        }
        hash.update(hex::decode(child).ok()?);
    }
    Some(hex::encode(hash.finalize()))
}

// verus-boundary eaedd6fb5642fe98edf88b2178ad61085871dd4f3cac664e2323d69d8503869f Feed the lowercase ASCII hexadecimal scan and byte count to hash_shape.
pub fn valid_hash(hash: &str) -> bool {
    crate::policy::hash_shape(
        hash.len(),
        hash.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)),
    )
}

// verus-boundary 620262342e8be4dc82d29a92fc0392f4f445c512895b31f3ee4699856091603b Bind the parsed checkpoint to the SHA-256 empty digest and the verified size and hash predicates.
pub fn valid_checkpoint(c: &Checkpoint) -> bool {
    crate::policy::checkpoint(c.size, valid_hash(&c.root), c.root == empty())
}

// RFC 9162 sections 2.1.3.2 and 2.1.4.2. Only left siblings contribute
// to the root of the old prefix. Unpaired rightmost nodes climb unmodified.
// verus-boundary 5845ea2b61758cb8762f292d0f4158961b27b133233a975fbd0e461433eeec84 Fold SHA-256 sibling bytes using sibling_left, trivial_prefix and verified_path.
fn rebuild(proof: &Proof, mut step: impl FnMut(bool, &str, &str)) -> Option<bool> {
    let (mut index, mut last, mut hash, path, root, prefix) = match proof {
        Proof::Inclusion {
            checkpoint,
            index,
            entry,
            path,
        } if *index < checkpoint.size => (
            *index,
            checkpoint.size - 1,
            leaf(entry),
            path.as_slice(),
            &checkpoint.root,
            None,
        ),
        Proof::Consistency {
            previous,
            checkpoint,
            path,
        } if previous.size <= checkpoint.size => {
            if previous.size == 0 || previous.size == checkpoint.size {
                return Some(crate::policy::trivial_prefix(
                    previous.size > 0 || previous.root == empty(),
                    previous.size != checkpoint.size || previous.root == checkpoint.root,
                    path.is_empty(),
                ));
            }
            let mut index = previous.size - 1;
            let mut last = checkpoint.size - 1;
            while index % 2 == 1 {
                index /= 2;
                last /= 2;
            }
            let (seed, siblings) = if index == 0 {
                (&previous.root, path.as_slice())
            } else {
                path.split_first()?
            };
            (
                index,
                last,
                seed.clone(),
                siblings,
                &checkpoint.root,
                Some(&previous.root),
            )
        }
        _ => return None,
    };
    let mut before = hash.clone();
    for sibling in path {
        if last == 0 {
            return None;
        }
        let left = crate::policy::sibling_left(index, last);
        if left {
            hash = branch(sibling, &hash)?;
            if prefix.is_some() {
                before = branch(sibling, &before)?;
            }
            while index > 0 && index % 2 == 0 {
                index /= 2;
                last /= 2;
            }
        } else {
            hash = branch(&hash, sibling)?;
        }
        step(left, sibling, &hash);
        index /= 2;
        last /= 2;
    }
    Some(crate::policy::verified_path(
        last == 0,
        &hash == root,
        prefix.is_some(),
        prefix == Some(&before),
    ))
}

// verus-boundary 17f856321c8c14de963b6eac0f35906ea5f983aebcc25c91348f8ee2ff1ef784 Record the successful SHA-256 fold for the browser's path display.
pub fn trace(proof: &Proof) -> Vec<(bool, String, String)> {
    let mut result = Vec::new();
    if rebuild(proof, |left, sibling, hash| {
        result.push((left, sibling.to_owned(), hash.to_owned()))
    }) != Some(true)
    {
        result.clear()
    }
    result
}

// verus-boundary 5d562ee289d3c66eb760bd99e5df6d3dc1f47b6f8ea8939ab89534fde696c5a5 Compare parsed proof and saved checkpoint bytes and submit the verified path to accepted.
pub fn verify(proof: &Proof, pinned: &Checkpoint) -> bool {
    let (anchor, checkpoint) = match proof {
        Proof::Inclusion { checkpoint, .. } => (checkpoint, checkpoint),
        Proof::Consistency {
            previous,
            checkpoint,
            ..
        } => (previous, checkpoint),
    };
    crate::policy::accepted(
        pinned.size,
        checkpoint.size,
        valid_checkpoint(checkpoint),
        valid_checkpoint(pinned),
        anchor == pinned,
        rebuild(proof, |_, _, _| {}) == Some(true),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub checkpoint: Checkpoint,
    pub entries: Vec<SnapshotEntry>,
    pub next_start: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotEntry {
    pub index: u64,
    pub entry: String,
}

/// Unpaired subtrees form the binary expansion of the number of leaves.
// verus-boundary b270d074d671de9f5ed4ef87672cfab6454458a66e04326d7823ddfd733e9bb1 Fold ordered UTF-8 snapshot rows into SHA-256 subtrees and check the result with snapshot_matches.
pub fn verify_snapshot(pages: &[Snapshot], pinned: &Checkpoint) -> bool {
    if !valid_checkpoint(pinned) || pages.is_empty() {
        return false;
    }
    let mut count = 0_u64;
    let mut peaks = Vec::<String>::new();
    for (i, page) in pages.iter().enumerate() {
        if page.checkpoint != *pinned
            || (page.entries.is_empty() && (pinned.size != 0 || pages.len() != 1))
        {
            return false;
        }
        for item in &page.entries {
            if item.index != count || count >= pinned.size {
                return false;
            }
            let mut hash = leaf(&item.entry);
            for _ in 0..count.trailing_ones() {
                let Some(parent) = peaks.pop().and_then(|left| branch(&left, &hash)) else {
                    return false;
                };
                hash = parent;
            }
            peaks.push(hash);
            count += 1;
        }
        if page.next_start != (i + 1 < pages.len()).then_some(count) {
            return false;
        }
    }
    let mut root = peaks.pop().unwrap_or_else(empty);
    while let Some(left) = peaks.pop() {
        let Some(parent) = branch(&left, &root) else {
            return false;
        };
        root = parent;
    }
    crate::policy::snapshot_matches(
        pages.last().is_some_and(|page| page.next_start.is_none()),
        pinned.root == root,
        pinned.size == count,
    )
}
