//! The LMXB binary format: decoding and encoding.
//!
//! See `docs/FORMAT.md` for the layout. In short: `"LMXB"`, u32 version 1, then a 16-byte header
//! and three areas (nodes, attribute lists, string pool), all addressed by offsets counted from
//! byte 8.

use std::collections::HashMap;

use crate::{Document, Element, Error, Node, Result};

pub const MAGIC: &[u8; 4] = b"LMXB";
pub const VERSION: u32 = 1;
/// Offsets in the file count from here (just after magic and version).
const BASE: usize = 8;
const HEADER: usize = 16;
const NODE: usize = 16;
const ATTR: usize = 8;
const NONE: u32 = u32::MAX;
/// Deeper trees are treated as corrupt (the deepest in the client is under 20).
const MAX_DEPTH: usize = 256;
/// How much memory a decode may take, about, per byte of input (at least [`MIN_BUDGET`]).
/// Nodes, attribute lists and strings are offsets, so a small crafted file can point at the same
/// ones over and over (children arrays shared at every level make a tree of 2^256 nodes from a
/// few hundred bytes). The client's files take well under this: their nodes are never shared,
/// only strings and attribute runs.
const BUDGET_PER_BYTE: usize = 64;
const MIN_BUDGET: usize = 64 << 20;
/// What a decoded node and a decoded attribute take, about, besides their strings' bytes.
const NODE_COST: usize = 96;
const ATTR_COST: usize = 48;

/// True if `bytes` start with the LMXB magic.
pub fn is_lmxb(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

/// Strings are raw bytes in the file. Every one in the client is ASCII apart from four
/// `\xff`-prefixed markers, so they map to Latin-1: each byte is the char with that code point.
fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|&b| b as char).collect()
}

fn to_latin1(s: &str) -> Result<Vec<u8>> {
    s.chars()
        .map(|c| match c as u32 {
            0 => Err(Error::Nul(s.to_owned())),
            n @ 1..=0xff => Ok(n as u8),
            _ => Err(Error::NotLatin1(c, s.to_owned())),
        })
        .collect()
}

struct Reader<'a> {
    d: &'a [u8],
    /// What is left of the decode's memory budget, in bytes (see [`BUDGET_PER_BYTE`]).
    budget: std::cell::Cell<usize>,
}

impl Reader<'_> {
    fn u32(&self, at: usize) -> Result<u32> {
        self.d
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            .ok_or(Error::OutOfBounds { what: "u32", offset: at })
    }

    fn u16(&self, at: usize) -> Result<u16> {
        self.d
            .get(at..at + 2)
            .map(|b| u16::from_le_bytes(b.try_into().unwrap()))
            .ok_or(Error::OutOfBounds { what: "u16", offset: at })
    }

    /// Takes `n` bytes of the budget.
    fn spend(&self, n: usize) -> Result<()> {
        let left = self.budget.get().checked_sub(n).ok_or(Error::Bloated)?;
        self.budget.set(left);
        Ok(())
    }

    fn string(&self, at: u32) -> Result<String> {
        let at = at as usize;
        let rest = self.d.get(at..).ok_or(Error::OutOfBounds { what: "string", offset: at })?;
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or(Error::OutOfBounds { what: "string terminator", offset: at })?;
        self.spend(1 + end)?;
        Ok(latin1(&rest[..end]))
    }

    fn node(&self, at: usize, depth: usize) -> Result<Node> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep(at));
        }
        self.spend(NODE_COST)?;
        let children = self.u32(at)?;
        let attrs = self.u32(at + 4)?;
        let name = self.string(self.u32(at + 8)?)?;
        let nc = self.u16(at + 12)? as usize;
        let na = self.u16(at + 14)? as usize;
        if children == NONE {
            // A text node: the "name" is the text.
            if attrs != NONE || nc != 0 || na != 0 {
                return Err(Error::BadTextNode(at));
            }
            return Ok(Node::Text(name));
        }
        // pay for what the vectors reserve before reserving it: children are decoded depth
        // first, so a chain of nodes each claiming 65535 children would otherwise reserve
        // gigabytes along the path before any child is read
        self.spend(ATTR_COST * na + std::mem::size_of::<Node>() * nc)?;
        let mut el = Element { name, attrs: Vec::with_capacity(na), children: Vec::with_capacity(nc) };
        for i in 0..na {
            let a = attrs as usize + ATTR * i;
            el.attrs.push((self.string(self.u32(a)?)?, self.string(self.u32(a + 4)?)?));
        }
        for i in 0..nc {
            el.children.push(self.node(children as usize + NODE * i, depth + 1)?);
        }
        Ok(Node::Element(el))
    }
}

/// Decode an LMXB body (starting with `"LMXB"`).
pub fn decode(bytes: &[u8]) -> Result<Document> {
    if !is_lmxb(bytes) {
        return Err(Error::NotLmxb);
    }
    let version = u32::from_le_bytes(bytes.get(4..8).ok_or(Error::Truncated)?.try_into().unwrap());
    if version != VERSION {
        return Err(Error::Version(version));
    }
    let d = &bytes[BASE..];
    let r = Reader { d, budget: std::cell::Cell::new(d.len().saturating_mul(BUDGET_PER_BYTE).max(MIN_BUDGET)) };
    let first = r.u32(0)? as usize;
    let count = r.u32(12)? as usize;
    // Guard against absurd counts before allocating.
    if count > r.d.len() / NODE {
        return Err(Error::OutOfBounds { what: "root count", offset: 12 });
    }
    let roots = (0..count).map(|i| r.node(first + NODE * i, 0)).collect::<Result<_>>()?;
    Ok(Document { roots })
}

/// A node as laid out in the node area, with offsets relative to its own area. Text nodes carry
/// `NONE` in both pointers.
struct RawNode {
    children: u32,
    attrs: u32,
    name: u32,
    nc: u16,
    na: u16,
}

#[derive(Default)]
struct Encoder {
    nodes: Vec<RawNode>,
    attrs: Vec<(u32, u32)>,
    /// Where each (name, value) record occurs in `attrs`, to find a list already written.
    attr_at: HashMap<(u32, u32), Vec<usize>>,
    pool: Vec<u8>,
    strings: HashMap<Vec<u8>, u32>,
}

impl Encoder {
    fn string(&mut self, s: &str) -> Result<u32> {
        let b = to_latin1(s)?;
        if let Some(&o) = self.strings.get(&b) {
            return Ok(o);
        }
        let o = self.pool.len() as u32;
        self.pool.extend_from_slice(&b);
        self.pool.push(0);
        self.strings.insert(b, o);
        Ok(o)
    }

    /// Index of `list` in the attribute area: the first place it already occurs as a run of
    /// records (whole, or part of a longer list, or across two), else appended at the end.
    fn attr_list(&mut self, list: &[(u32, u32)]) -> usize {
        if let Some(starts) = self.attr_at.get(&list[0]) {
            for &at in starts {
                if self.attrs.get(at..at + list.len()) == Some(list) {
                    return at;
                }
            }
        }
        let at = self.attrs.len();
        for (i, &rec) in list.iter().enumerate() {
            self.attr_at.entry(rec).or_default().push(at + i);
        }
        self.attrs.extend_from_slice(list);
        at
    }

    fn reserve(&mut self, n: usize) -> usize {
        let at = self.nodes.len();
        self.nodes.extend((0..n).map(|_| RawNode { children: 0, attrs: 0, name: 0, nc: 0, na: 0 }));
        at
    }

    /// Fill in the node in `slot`, then lay out its children array and recurse, the order the
    /// client's files use (children arrays depth-first, strings in first-use order).
    fn node(&mut self, slot: usize, node: &Node) -> Result<()> {
        match node {
            Node::Text(t) => {
                let name = self.string(t)?;
                self.nodes[slot] = RawNode { children: NONE, attrs: NONE, name, nc: 0, na: 0 };
            }
            Node::Element(el) => {
                let nc = u16::try_from(el.children.len()).map_err(|_| Error::TooMany("children", el.name.clone()))?;
                let na = u16::try_from(el.attrs.len()).map_err(|_| Error::TooMany("attributes", el.name.clone()))?;
                let name = self.string(&el.name)?;
                let mut list = Vec::with_capacity(el.attrs.len());
                for (k, v) in &el.attrs {
                    let k = self.string(k)?;
                    list.push((k, self.string(v)?));
                }
                let attrs = if list.is_empty() { NONE } else { (self.attr_list(&list) * ATTR) as u32 };
                let first = if nc == 0 { 0 } else { self.reserve(nc as usize) };
                self.nodes[slot] = RawNode { children: first as u32, attrs, name, nc, na };
                for (i, c) in el.children.iter().enumerate() {
                    self.node(first + i, c)?;
                }
            }
        }
        Ok(())
    }
}

/// Encode a document as LMXB. Decoding a client file and encoding the result gives back the
/// same bytes.
pub fn encode(doc: &Document) -> Result<Vec<u8>> {
    let mut e = Encoder::default();
    let n = doc.roots.len();
    e.reserve(n);
    for (i, r) in doc.roots.iter().enumerate() {
        e.node(i, r)?;
    }
    let nodes_at = HEADER;
    let attrs_at = nodes_at + e.nodes.len() * NODE;
    let pool_at = attrs_at + e.attrs.len() * ATTR;
    let total = pool_at + e.pool.len();
    if total > u32::MAX as usize {
        return Err(Error::TooLarge);
    }
    let mut out = Vec::with_capacity(BASE + total);
    let put = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    out.extend_from_slice(MAGIC);
    put(&mut out, VERSION);
    put(&mut out, nodes_at as u32);
    // The header stores where each area ends, minus one.
    put(&mut out, attrs_at as u32 - 1);
    put(&mut out, pool_at as u32 - 1);
    put(&mut out, n as u32);
    for raw in &e.nodes {
        let text = raw.children == NONE;
        let children = if text || raw.nc == 0 { raw.children } else { (nodes_at + raw.children as usize * NODE) as u32 };
        let attrs = if raw.attrs == NONE { NONE } else { attrs_at as u32 + raw.attrs };
        put(&mut out, children);
        put(&mut out, attrs);
        put(&mut out, pool_at as u32 + raw.name);
        out.extend_from_slice(&raw.nc.to_le_bytes());
        out.extend_from_slice(&raw.na.to_le_bytes());
    }
    for &(k, v) in &e.attrs {
        put(&mut out, pool_at as u32 + k);
        put(&mut out, pool_at as u32 + v);
    }
    out.extend_from_slice(&e.pool);
    Ok(out)
}

/// Summary of an LMXB body's header and areas, for `lmxb info`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub roots: u32,
    pub nodes: usize,
    pub attrs: usize,
    pub pool_bytes: usize,
}

pub fn info(bytes: &[u8]) -> Result<Info> {
    if !is_lmxb(bytes) {
        return Err(Error::NotLmxb);
    }
    let r = Reader { d: bytes.get(BASE..).ok_or(Error::Truncated)?, budget: std::cell::Cell::new(0) };
    let nodes_at = r.u32(0)? as usize;
    let attrs_at = r.u32(4)? as usize + 1;
    let pool_at = r.u32(8)? as usize + 1;
    Ok(Info {
        roots: r.u32(12)?,
        nodes: attrs_at.saturating_sub(nodes_at) / NODE,
        attrs: pool_at.saturating_sub(attrs_at) / ATTR,
        pool_bytes: r.d.len().saturating_sub(pool_at),
    })
}
