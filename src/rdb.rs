//! The client's resource database: `RDB/RDBHashIndex.bin` and the `RDB/<type>/<MD5>.rdbres`
//! files, plus the patch server's rdb-cache for resources the install does not have.
//!
//! `RDBHashIndex.bin`: `"RDHI"`, u32 version (7), u32 resource count, u32 type count, then per
//! type: u32 type, u32 n, and n records of 47 bytes: u32 id, u32 size, u32 (unknown), md5[16] of
//! the uncompressed body (it names the file), u8 flags, 18 bytes (unknown). A second section of
//! per-resource dependency lists follows and is not read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::Error;

const RECORD: usize = 47;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub size: u32,
    pub md5: [u8; 16],
    pub flags: u8,
}

impl Entry {
    pub fn md5_hex(&self) -> String {
        self.md5.iter().map(|b| format!("{b:02X}")).collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RdbError {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("RDBHashIndex.bin: {0}")]
    Index(&'static str),
    #[error("no resource {0}/{1} in the index")]
    Unknown(u32, u32),
    #[error("resource {0}/{1} ({2}) is in the index but not in the install or the rdb-cache")]
    Missing(u32, u32, String),
    #[error(transparent)]
    Lmxb(#[from] Error),
}

pub struct Rdb {
    client: PathBuf,
    cache: Option<PathBuf>,
    /// (type, id) -> entry
    pub index: BTreeMap<(u32, u32), Entry>,
}

fn read(p: &Path) -> std::result::Result<Vec<u8>, RdbError> {
    std::fs::read(p).map_err(|e| RdbError::Io(p.to_owned(), e))
}

/// Parse `RDBHashIndex.bin`.
pub fn parse_index(d: &[u8]) -> std::result::Result<BTreeMap<(u32, u32), Entry>, RdbError> {
    let u32_at = |o: usize| -> std::result::Result<u32, RdbError> {
        d.get(o..o + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).ok_or(RdbError::Index("truncated"))
    };
    if !d.starts_with(b"RDHI") {
        return Err(RdbError::Index("no \"RDHI\" magic"));
    }
    let total = u32_at(8)? as usize;
    let types = u32_at(12)?;
    let mut out = BTreeMap::new();
    let mut o = 16;
    for _ in 0..types {
        let (t, n) = (u32_at(o)?, u32_at(o + 4)? as usize);
        o += 8;
        for _ in 0..n {
            let rec = d.get(o..o + RECORD).ok_or(RdbError::Index("truncated"))?;
            let id = u32::from_le_bytes(rec[0..4].try_into().unwrap());
            let size = u32::from_le_bytes(rec[4..8].try_into().unwrap());
            let md5 = rec[12..28].try_into().unwrap();
            out.insert((t, id), Entry { size, md5, flags: rec[28] });
            o += RECORD;
        }
    }
    if out.len() != total {
        return Err(RdbError::Index("resource count does not match the records"));
    }
    Ok(out)
}

impl Rdb {
    /// `client` is the install folder (the one holding `RDB/`); `cache` the patch server's
    /// rdb-cache folder (holding `rdb/res/`), if any.
    pub fn open(client: impl Into<PathBuf>, cache: Option<PathBuf>) -> std::result::Result<Self, RdbError> {
        let client = client.into();
        let index = parse_index(&read(&client.join("RDB/RDBHashIndex.bin"))?)?;
        Ok(Rdb { client, cache, index })
    }

    pub fn types(&self) -> BTreeMap<u32, usize> {
        let mut m = BTreeMap::new();
        for &(t, _) in self.index.keys() {
            *m.entry(t).or_default() += 1;
        }
        m
    }

    pub fn ids(&self, t: u32) -> impl Iterator<Item = u32> + '_ {
        self.index.range((t, 0)..=(t, u32::MAX)).map(|(&(_, id), _)| id)
    }

    /// Path of a resource in the install (it may not exist).
    pub fn path(&self, t: u32, id: u32) -> Option<PathBuf> {
        let e = self.index.get(&(t, id))?;
        Some(self.client.join(format!("RDB/{t}/{}.rdbres", e.md5_hex())))
    }

    /// The body of a resource, without the `.rdbres` header or `IOz1` wrapper.
    pub fn body(&self, t: u32, id: u32) -> std::result::Result<Vec<u8>, RdbError> {
        let e = self.index.get(&(t, id)).ok_or(RdbError::Unknown(t, id))?;
        let h = e.md5_hex();
        let p = self.client.join(format!("RDB/{t}/{h}.rdbres"));
        if p.exists() {
            let b = read(&p)?;
            // Most files start with (type, id|flags, 1); some are the bare body.
            if b.len() >= 12 && b[0..4] == t.to_le_bytes() {
                return Ok(b[12..].to_vec());
            }
            return Ok(b);
        }
        if let Some(cache) = &self.cache {
            let h = h.to_lowercase();
            let c = cache.join("rdb/res").join(&h[..2]).join(&h[2..3]).join(&h[3..]);
            for cand in [c.clone(), c.with_file_name(h[3..].to_uppercase())] {
                if cand.exists() {
                    return Ok(crate::unwrap(&read(&cand)?)?.into_owned());
                }
            }
        }
        Err(RdbError::Missing(t, id, h))
    }
}
