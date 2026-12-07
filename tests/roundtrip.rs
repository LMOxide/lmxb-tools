use lmxb::{Document, Element, Node};

fn el(name: &str, attrs: &[(&str, &str)], children: Vec<Node>) -> Node {
    Node::Element(Element {
        name: name.into(),
        attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        children,
    })
}

fn text(t: &str) -> Node {
    Node::Text(t.into())
}

/// 1010510/1 from the client: one root `<territories/>` with no attributes or children.
const TERRITORIES: &[u8] = b"LMXB\x01\0\0\0\x10\0\0\0\x1f\0\0\0\x1f\0\0\0\x01\0\0\0\0\0\0\0\xff\xff\xff\xff \0\0\0\0\0\0\0territories\0";

/// 1010503/791 from the client: the player's movement set.
fn movement_set() -> Vec<u8> {
    let mut b = Vec::new();
    for w in [
        "4c4d584201000000100000001f0000005f000000010000000000000020000000",
        "6000000000000800 6c00000080000000 8400000080000000 9900000080000000",
        "a6000000b6000000 ba00000080000000 c8000000d3000000 d7000000e1000000",
        "e5000000ea000000",
    ] {
        let h: String = w.split_whitespace().collect();
        b.extend((0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()));
    }
    for s in [
        "movementset", "basereverserunspeed", "5.6", "basereversewalkspeed", "baserunspeed",
        "basesprintspeed", "8.0", "basewalkspeed", "jumpheight", "1.3", "jumpspeed", "-30", "name",
        "PlayerMovementSet",
    ] {
        b.extend_from_slice(s.as_bytes());
        b.push(0);
    }
    b
}

#[test]
fn decodes_and_reencodes_client_files() {
    let doc = lmxb::decode(TERRITORIES).unwrap();
    assert_eq!(doc.roots, vec![el("territories", &[], vec![])]);
    assert_eq!(lmxb::encode(&doc).unwrap(), TERRITORIES);

    let b = movement_set();
    let doc = lmxb::decode(&b).unwrap();
    let Node::Element(root) = &doc.roots[0] else { panic!() };
    assert_eq!(root.attr("name"), Some("PlayerMovementSet"));
    assert_eq!(root.attr("basewalkspeed"), Some("5.6"));
    assert_eq!(root.attrs.len(), 8);
    assert_eq!(lmxb::encode(&doc).unwrap(), b);
    let xml = lmxb::xml::to_string(&doc);
    assert!(xml.contains(r#"<movementset basereverserunspeed="5.6""#), "{xml}");
    assert_eq!(lmxb::encode(&lmxb::xml::from_str(&xml).unwrap()).unwrap(), b);
}

fn sample() -> Document {
    Document {
        roots: vec![
            el(
                "animsys",
                &[("skeleton", "735")],
                vec![
                    el("relative", &[("bone", "head")], vec![el("rotation", &[], vec![text("0 180 0")])]),
                    el("empty", &[], vec![text("")]),
                    el("leaf", &[], vec![]),
                    el("script", &[("code", "a < b && c\t\"d\"\r\n")], vec![text("return x\r\n")]),
                    el("marker", &[("name", "\u{ff}FXblock")], vec![]),
                    el("mixed", &[], vec![text(" a "), el("b", &[], vec![]), text("c")]),
                ],
            ),
            el("second", &[("level", "1"), ("value", "5")], vec![]),
            el("third", &[("value", "5")], vec![]),
        ],
    }
}

#[test]
fn xml_and_json_round_trip() {
    let doc = sample();
    let xml = lmxb::xml::to_string(&doc);
    assert!(xml.contains("<rotation>0 180 0</rotation>"), "{xml}");
    assert!(xml.contains("<empty></empty>") && xml.contains("<leaf/>"), "{xml}");
    assert!(xml.contains(r#"code="a &lt; b &amp;&amp; c&#9;&quot;d&quot;&#13;&#10;""#), "{xml}");
    assert!(xml.contains(&format!("<{}", lmxb::xml::WRAPPER)));
    assert_eq!(lmxb::xml::from_str(&xml).unwrap(), doc);
    assert_eq!(lmxb::json::from_str(&lmxb::json::to_string(&doc)).unwrap(), doc);
    let bytes = lmxb::encode(&doc).unwrap();
    assert_eq!(lmxb::decode(&bytes).unwrap(), doc);
}

#[test]
fn attribute_runs_are_shared() {
    // `third`'s single attribute is the tail of `second`'s list, so it takes no new record.
    let doc = sample();
    let info = lmxb::info(&lmxb::encode(&doc).unwrap()).unwrap();
    // skeleton, bone, code, name, level+value: 6 records; `third` adds none.
    assert_eq!(info.attrs, 6);
    assert_eq!(info.roots, 3);
}

#[test]
fn trim_text_option() {
    let x = "<a>\n\t\t0 180 0\n\t</a>";
    let Node::Element(e) = &lmxb::xml::from_str(x).unwrap().roots[0] else { panic!() };
    assert_eq!(e.children, vec![text("\n\t\t0 180 0\n\t")]);
    let opts = lmxb::xml::ReadOptions { trim_text: true };
    let Node::Element(e) = &lmxb::xml::from_str_with(x, opts).unwrap().roots[0] else { panic!() };
    assert_eq!(e.children, vec![text("0 180 0")]);
}

#[test]
fn hand_written_xml() {
    let x = r#"<?xml version="1.0"?>
<!-- a comment -->
<cars>
    <rule permission="allow"><![CDATA[x < y]]></rule>
    <objectgroup type="7" value="112"/>
</cars>"#;
    let doc = lmxb::xml::from_str(x).unwrap();
    assert_eq!(
        doc.roots,
        vec![el(
            "cars",
            &[],
            vec![el("rule", &[("permission", "allow")], vec![text("x < y")]), el("objectgroup", &[("type", "7"), ("value", "112")], vec![])]
        )]
    );
}

#[test]
fn rejects_bad_input() {
    assert!(matches!(lmxb::decode(b"nope"), Err(lmxb::Error::NotLmxb)));
    let mut b = TERRITORIES.to_vec();
    b.truncate(30);
    assert!(lmxb::decode(&b).is_err());
    // A node whose children point at itself.
    let mut b = TERRITORIES.to_vec();
    b[24..28].copy_from_slice(&16u32.to_le_bytes());
    b[36..38].copy_from_slice(&1u16.to_le_bytes());
    assert!(matches!(lmxb::decode(&b), Err(lmxb::Error::TooDeep(_))));
    let doc = Document { roots: vec![el("x", &[("k", "\u{263a}")], vec![])] };
    assert!(matches!(lmxb::encode(&doc), Err(lmxb::Error::NotLatin1(..))));
    assert!(lmxb::xml::from_str("<a><b></a>").is_err());
    assert!(lmxb::xml::from_str("<a/><b/>").is_err());
}

#[test]
fn unwrap_containers() {
    let mut rdbres = Vec::new();
    rdbres.extend_from_slice(&1010510u32.to_le_bytes());
    rdbres.extend_from_slice(&1u32.to_le_bytes());
    rdbres.extend_from_slice(&1u32.to_le_bytes());
    rdbres.extend_from_slice(TERRITORIES);
    assert_eq!(lmxb::unwrap(&rdbres).unwrap().as_ref(), TERRITORIES);

    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(TERRITORIES).unwrap();
    let mut ioz = b"IOz1".to_vec();
    ioz.extend_from_slice(&(TERRITORIES.len() as u32).to_le_bytes());
    ioz.extend(z.finish().unwrap());
    assert_eq!(lmxb::unwrap(&ioz).unwrap().as_ref(), TERRITORIES);
}

/// Every LMXB resource in a real install re-encodes to the same bytes. Runs only when
/// `LMO_CLIENT` points at a client folder (`LMO_RDB_CACHE` optional).
#[test]
fn client_install_round_trips() {
    let Ok(client) = std::env::var("LMO_CLIENT") else {
        eprintln!("LMO_CLIENT not set; skipping");
        return;
    };
    let rdb = lmxb::rdb::Rdb::open(client, std::env::var_os("LMO_RDB_CACHE").map(Into::into)).unwrap();
    let mut n = 0;
    for &(t, id) in rdb.index.keys() {
        let Ok(body) = rdb.body(t, id) else { continue };
        if !lmxb::is_lmxb(&body) {
            continue;
        }
        let doc = lmxb::decode(&body).unwrap_or_else(|e| panic!("{t}/{id}: {e}"));
        assert!(lmxb::encode(&doc).unwrap() == body, "{t}/{id} re-encodes differently");
        assert!(lmxb::xml::from_str(&lmxb::xml::to_string(&doc)).unwrap() == doc, "{t}/{id} XML");
        n += 1;
    }
    eprintln!("{n} LMXB resources round-trip");
    assert!(n > 0);
}

/// A file of 100 levels of two-node children arrays, where both nodes of a level have the next
/// level's array as their children: under 4 KB, and 2^100 nodes if decoded naively. It is refused
/// once it passes the budget.
#[test]
fn shared_children_arrays_are_refused() {
    const LEVELS: u32 = 100;
    let node = |b: &mut Vec<u8>, children: u32, nc: u16, name: u32| {
        for v in [children, u32::MAX, name] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&nc.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
    };
    // offsets from byte 8: header, the root at 16, level k's array at 32 + 32k, then the empty name
    let pool = 32 + 32 * LEVELS;
    let mut b = b"LMXB\x01\0\0\0".to_vec();
    for v in [16u32, pool - 1, pool - 1, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    node(&mut b, 32, 2, pool);
    for k in 0..LEVELS {
        let (children, nc) = if k + 1 < LEVELS { (32 + 32 * (k + 1), 2) } else { (0, 0) };
        node(&mut b, children, nc, pool);
        node(&mut b, children, nc, pool);
    }
    b.push(0);
    assert!(b.len() < 4096);
    assert!(matches!(lmxb::decode(&b), Err(lmxb::Error::Bloated)), "{:?}", lmxb::decode(&b).map(|_| ()));
}

/// A chain of nodes that each claim 65535 children (only the first one there) is refused before
/// the reserved child vectors add up: they're paid for before they're allocated.
#[test]
fn claimed_children_are_paid_for_first() {
    const LEVELS: u32 = 200;
    // offsets from byte 8: header (16), then one node per level (16 each), then the empty name
    let pool = 16 + 16 * LEVELS;
    let mut b = b"LMXB\x01\0\0\0".to_vec();
    for v in [16u32, pool - 1, pool - 1, 1] {
        b.extend_from_slice(&v.to_le_bytes());
    }
    for k in 0..LEVELS {
        // each node's children start at the next level's node
        let children = if k + 1 < LEVELS { 16 + 16 * (k + 1) } else { 0 };
        let nc: u16 = if k + 1 < LEVELS { u16::MAX } else { 0 };
        for v in [children, u32::MAX, pool] {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.extend_from_slice(&nc.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
    }
    b.push(0);
    assert!(b.len() < 8192);
    assert!(matches!(lmxb::decode(&b), Err(lmxb::Error::Bloated)), "{:?}", lmxb::decode(&b).map(|_| ()));
}

/// IOz1 data that inflates past the limit is refused, not read whole.
#[test]
fn inflation_is_capped() {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    let zeros = vec![0u8; 1 << 20];
    for _ in 0..(lmxb::MAX_INFLATED >> 20) + 1 {
        z.write_all(&zeros).unwrap();
    }
    let mut b = b"IOz1\0\0\0\0".to_vec();
    b.extend(z.finish().unwrap());
    assert!(matches!(lmxb::unwrap(&b), Err(lmxb::Error::InflatedTooLarge)));
}
