//! LMXB documents as XML text.
//!
//! A single root is written as the XML document element. Several roots (merged resources) go
//! under a [`WRAPPER`] element, which [`from_str`] removes again.
//!
//! Whitespace is kept exactly: elements holding text are written on one line, and characters an
//! XML parser would normalise (`\r`, and tabs and newlines in attributes) are written as
//! character references. When reading, whitespace-only text between child elements is
//! indentation and is dropped; `<a></a>` is one empty text node and `<a/>` is none.

use std::fmt::Write;

use quick_xml::events::{BytesStart, Event};

use crate::{Document, Element, Error, Node, Result};

/// The element that holds the roots of a document with more than one.
pub const WRAPPER: &str = "lmxb-roots";

/// Write a document as indented XML (two spaces per level).
pub fn to_string(doc: &Document) -> String {
    let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    match doc.roots.as_slice() {
        [Node::Element(root)] => element(&mut s, root, 0, true),
        roots => {
            let _ = write!(s, "<{WRAPPER} count=\"{}\">", roots.len());
            // Text roots (none in the client) would pick up the indentation, so go inline.
            let pretty = !roots.iter().any(|r| matches!(r, Node::Text(_)));
            if pretty {
                s.push('\n');
            }
            for r in roots {
                node(&mut s, r, 1, pretty);
            }
            let _ = writeln!(s, "</{WRAPPER}>");
        }
    }
    s
}

/// Write one node, e.g. a single root of a merged resource, as its own XML document.
pub fn node_to_string(n: &Node) -> String {
    to_string(&Document { roots: vec![n.clone()] })
}

fn indent(s: &mut String, depth: usize) {
    for _ in 0..depth {
        s.push_str("  ");
    }
}

fn node(s: &mut String, n: &Node, depth: usize, pretty: bool) {
    match n {
        Node::Element(e) => element(s, e, depth, pretty),
        Node::Text(t) => {
            if pretty {
                indent(s, depth);
            }
            escape(s, t, false);
            if pretty {
                s.push('\n');
            }
        }
    }
}

fn element(s: &mut String, e: &Element, depth: usize, pretty: bool) {
    if pretty {
        indent(s, depth);
    }
    s.push('<');
    s.push_str(&e.name);
    for (k, v) in &e.attrs {
        s.push(' ');
        s.push_str(k);
        s.push_str("=\"");
        escape(s, v, true);
        s.push('"');
    }
    if e.children.is_empty() {
        s.push_str("/>");
    } else {
        s.push('>');
        // Indenting around text would change it, so elements with text are written inline.
        let inline = !pretty || e.children.iter().any(|c| matches!(c, Node::Text(_)));
        if inline {
            for c in &e.children {
                node(s, c, 0, false);
            }
        } else {
            s.push('\n');
            for c in &e.children {
                node(s, c, depth + 1, true);
            }
            indent(s, depth);
        }
        s.push_str("</");
        s.push_str(&e.name);
        s.push('>');
    }
    if pretty {
        s.push('\n');
    }
}

fn escape(s: &mut String, t: &str, attr: bool) {
    for c in t.chars() {
        match c {
            '&' => s.push_str("&amp;"),
            '<' => s.push_str("&lt;"),
            '>' => s.push_str("&gt;"),
            '"' if attr => s.push_str("&quot;"),
            '\n' | '\t' if attr => {
                let _ = write!(s, "&#{};", c as u32);
            }
            '\n' | '\t' => s.push(c),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(s, "&#{};", c as u32);
            }
            c => s.push(c),
        }
    }
}

fn xml_err(e: impl std::fmt::Display, r: &quick_xml::Reader<&[u8]>) -> Error {
    Error::Xml(format!("{e} (at byte {})", r.buffer_position()))
}

/// An element being read, with whether it had any text event yet.
struct Open {
    el: Element,
    text: Option<String>,
}

impl Open {
    fn flush(&mut self) {
        if let Some(t) = self.text.take() {
            self.el.children.push(Node::Text(t));
        }
    }

    fn finish(mut self) -> Element {
        self.flush();
        let has_elements = self.el.children.iter().any(|c| matches!(c, Node::Element(_)));
        if has_elements {
            self.el.children.retain(|c| !matches!(c, Node::Text(t) if t.trim().is_empty()));
        } else if self.el.children.is_empty() {
            // Start and end tag with nothing between: one empty text node.
            self.el.children.push(Node::Text(String::new()));
        }
        self.el
    }
}

fn start(e: &BytesStart, r: &quick_xml::Reader<&[u8]>) -> Result<Element> {
    let name = std::str::from_utf8(e.name().as_ref()).map_err(|x| xml_err(x, r))?.to_owned();
    let mut el = Element { name, ..Default::default() };
    for a in e.attributes() {
        let a = a.map_err(|x| xml_err(x, r))?;
        let k = std::str::from_utf8(a.key.as_ref()).map_err(|x| xml_err(x, r))?.to_owned();
        let v = a.unescape_value().map_err(|x| xml_err(x, r))?.into_owned();
        el.attrs.push((k, v));
    }
    Ok(el)
}

/// Options for [`from_str_with`].
#[derive(Debug, Clone, Copy, Default)]
pub struct ReadOptions {
    /// Trim whitespace around text, as the client's own XML-to-LMXB converter did: its source
    /// files wrap text onto indented lines (`<rotation>\n\t\t0 180 0\n\t</rotation>`). Off by
    /// default, because LMXB text can genuinely end in whitespace (`...\r\n` in effect packages).
    pub trim_text: bool,
}

/// Read XML text (as written by [`to_string`], or hand-written) into a document, keeping
/// whitespace exactly.
pub fn from_str(text: &str) -> Result<Document> {
    from_str_with(text, ReadOptions::default())
}

pub fn from_str_with(text: &str, opts: ReadOptions) -> Result<Document> {
    let mut r = quick_xml::Reader::from_reader(text.as_bytes());
    let mut stack: Vec<Open> = Vec::new();
    let mut top: Option<Element> = None;
    let push_child = |stack: &mut Vec<Open>, top: &mut Option<Element>, el: Element| -> Result<()> {
        match stack.last_mut() {
            Some(p) => {
                p.flush();
                p.el.children.push(Node::Element(el));
                Ok(())
            }
            None if top.is_none() => {
                *top = Some(el);
                Ok(())
            }
            None => Err(Error::Xml("more than one document element".into())),
        }
    };
    loop {
        match r.read_event().map_err(|x| xml_err(x, &r))? {
            Event::Start(e) => {
                let el = start(&e, &r)?;
                if stack.is_empty() && top.is_some() {
                    return Err(Error::Xml("more than one document element".into()));
                }
                stack.push(Open { el, text: None });
            }
            Event::Empty(e) => {
                let el = start(&e, &r)?;
                push_child(&mut stack, &mut top, el)?;
            }
            Event::End(_) => {
                let open = stack.pop().ok_or_else(|| xml_err("unexpected end tag", &r))?;
                let mut el = open.finish();
                if opts.trim_text {
                    for c in &mut el.children {
                        if let Node::Text(t) = c {
                            *t = t.trim().to_owned();
                        }
                    }
                }
                push_child(&mut stack, &mut top, el)?;
            }
            Event::Text(t) => {
                let t = t.unescape().map_err(|x| xml_err(x, &r))?;
                match stack.last_mut() {
                    Some(p) => p.text.get_or_insert_with(String::new).push_str(&t),
                    None if t.trim().is_empty() => {}
                    None => return Err(xml_err("text outside the document element", &r)),
                }
            }
            Event::CData(c) => {
                let c = String::from_utf8(c.into_inner().into_owned()).map_err(|x| xml_err(x, &r))?;
                match stack.last_mut() {
                    Some(p) => p.text.get_or_insert_with(String::new).push_str(&c),
                    None => return Err(xml_err("CDATA outside the document element", &r)),
                }
            }
            Event::Eof => break,
            // Declarations, comments, processing instructions, doctypes.
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(Error::Xml(format!("<{}> is not closed", stack.last().unwrap().el.name)));
    }
    let top = top.ok_or_else(|| Error::Xml("no document element".into()))?;
    if top.name == WRAPPER {
        let mut roots = top.children;
        roots.retain(|c| !matches!(c, Node::Text(t) if t.trim().is_empty()));
        return Ok(Document { roots });
    }
    Ok(Document { roots: vec![Node::Element(top)] })
}
