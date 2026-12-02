//! LMXB, the binary XML that LEGO Minifigures Online stores many RDB resources in (monster data,
//! effect packages, animation systems, territories, ...), and a reader for the client's RDB.
//!
//! ```no_run
//! let bytes = std::fs::read("1010503-791.lmxb")?;
//! let doc = lmxb::decode(lmxb::unwrap(&bytes)?.as_ref())?;
//! println!("{}", lmxb::xml::to_string(&doc));
//! assert_eq!(lmxb::encode(&doc)?, bytes);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::borrow::Cow;
use std::io::Read;

mod format;
pub mod json;
pub mod rdb;
pub mod xml;

pub use format::{Info, decode, encode, info, is_lmxb};

/// One LMXB file: usually a single root, but merged resources (id 1, or id 0 for effect packages)
/// hold one root per individual resource.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Document {
    pub roots: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    /// Text content, e.g. the `0 180 0` in `<rotation>0 180 0</rotation>`. `<a></a>` holds one
    /// empty text node, `<a/>` none.
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    /// In file order (which is not alphabetical). Names are unique within an element.
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|c| match c {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not an LMXB file (no \"LMXB\" magic)")]
    NotLmxb,
    #[error("unsupported LMXB version {0}")]
    Version(u32),
    #[error("file is truncated")]
    Truncated,
    #[error("{what} at offset {offset} is outside the file")]
    OutOfBounds { what: &'static str, offset: usize },
    #[error("node at offset {0} is a text node with attributes or children")]
    BadTextNode(usize),
    #[error("nodes nest too deeply at offset {0} (corrupt or cyclic file)")]
    TooDeep(usize),
    #[error("element <{1}> has more than 65535 {0}")]
    TooMany(&'static str, String),
    #[error("{0:?} contains a NUL character, which LMXB cannot store")]
    Nul(String),
    #[error("{0:?} in {1:?} is outside Latin-1; LMXB strings are single bytes")]
    NotLatin1(char, String),
    #[error("encoded file would be larger than 4 GiB")]
    TooLarge,
    #[error("the file decodes to far more than its size allows (corrupt, or nodes and strings reused over and over)")]
    Bloated,
    #[error("IOz1 data inflates to more than {} MiB", MAX_INFLATED >> 20)]
    InflatedTooLarge,
    #[error("IOz1 data: {0}")]
    Zlib(#[from] std::io::Error),
    #[error("XML: {0}")]
    Xml(String),
    #[error("JSON: {0}")]
    Json(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The most [`unwrap`] inflates `IOz1` data to (the client's largest resources are a few MiB).
pub const MAX_INFLATED: u64 = 1 << 30;

/// Strip the wrappers a resource body can come in: the 12-byte `.rdbres` header (u32 type,
/// u32 id|flags, u32 1) and `IOz1` zlib compression (as the patch server's rdb-cache stores
/// them). Anything else is returned unchanged.
pub fn unwrap(bytes: &[u8]) -> Result<Cow<'_, [u8]>> {
    if let Some(rest) = bytes.strip_prefix(b"IOz1") {
        let z = rest.get(4..).ok_or(Error::Truncated)?;
        let mut out = Vec::new();
        flate2::read::ZlibDecoder::new(z).take(MAX_INFLATED + 1).read_to_end(&mut out)?;
        if out.len() as u64 > MAX_INFLATED {
            return Err(Error::InflatedTooLarge);
        }
        return Ok(Cow::Owned(out));
    }
    if !is_lmxb(bytes) && bytes.len() >= 16 && is_lmxb(&bytes[12..]) {
        return Ok(Cow::Borrowed(&bytes[12..]));
    }
    Ok(Cow::Borrowed(bytes))
}
