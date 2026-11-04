# lmxb-tools

Read and write **LMXB**, the binary XML that LEGO Minifigures Online keeps much of its game data
in: monster data, effect packages, animation systems, territories, character state groups and
more. `lmxb` converts it to XML or JSON and back, and pulls resources straight out of a client
install's RDB.

The conversion is exact. Every one of the 1,808 LMXB resources in the client decodes and encodes
back to the same bytes, whether directly or through XML or JSON. The client's original XML
sources, where the install still has them, encode to exactly the LMXB files the client ships.

## Download

Prebuilt binaries are on the [latest release](https://github.com/LMOxide/lmxb-tools/releases/latest):

| Platform | File |
|---|---|
| Linux x86_64 | [`lmxb-linux-x86_64`](https://github.com/LMOxide/lmxb-tools/releases/latest/download/lmxb-linux-x86_64) |
| Linux arm64 | [`lmxb-linux-arm64`](https://github.com/LMOxide/lmxb-tools/releases/latest/download/lmxb-linux-arm64) |
| Windows | [`lmxb-windows.exe`](https://github.com/LMOxide/lmxb-tools/releases/latest/download/lmxb-windows.exe) |
| macOS (universal) | [`lmxb-macos.tar.gz`](https://github.com/LMOxide/lmxb-tools/releases/latest/download/lmxb-macos.tar.gz) |

Or build it yourself: `cargo install --git https://github.com/LMOxide/lmxb-tools`.

## Usage

```sh
# LMXB to XML (raw LMXB, .rdbres or IOz1-compressed input; stdin/stdout when no file is given)
lmxb decode monster.lmxb -o monster.xml
lmxb decode monster.lmxb --format json
# a merged resource, one file per root (named by index, ExternalID and name)
lmxb decode effectpackages.lmxb --split effects/

# XML or JSON back to LMXB
lmxb encode monster.xml -o monster.lmxb
# hand-indented XML whose text is wrapped onto its own lines, like the client's own sources
lmxb encode source.xml --trim-text -o out.lmxb

lmxb info monster.lmxb
```

From a client install (`--client`, or set `LMO_CLIENT`, to the folder holding `RDB/`):

```sh
export LMO_CLIENT="/path/to/LEGO Minifigures Online"
lmxb rdb types                     # resource count per type
lmxb rdb ids 1010514               # ids of one type
lmxb rdb decode 1010503 791        # one resource as XML
lmxb rdb get 1010514 0 -o raw.bin  # one resource body as stored
lmxb rdb export out/ -t 1010514    # every LMXB resource (of a type) as out/<type>/<id>.xml
lmxb rdb verify                    # check every LMXB resource round-trips
```

`--cache` (`LMO_RDB_CACHE`) adds an LMOxide patch server's rdb-cache folder, for resources the
install doesn't have.

### XML conventions

- A single root is the document element. Merged resources hold several roots, which go under
  `<lmxb-roots count="N">`; `encode` removes that wrapper again.
- Attribute order is kept.
- Whitespace in text is kept exactly. Elements that hold text are written on one line, and `\r`,
  plus tabs and newlines inside attributes, are written as character references. When reading,
  whitespace-only text between child elements is treated as indentation.
- `<a></a>` is an element holding one empty text node and `<a/>` an element with none. The format
  tells them apart, so the XML does too.
- Strings are single bytes in LMXB, so text outside Latin-1 can't be encoded.

## Library

```rust
let bytes = std::fs::read("monster.lmxb")?;
let doc = lmxb::decode(&lmxb::unwrap(&bytes)?)?;
for root in &doc.roots {
    if let lmxb::Node::Element(e) = root {
        println!("{} {:?}", e.name, e.attr("name"));
    }
}
let xml = lmxb::xml::to_string(&doc);
assert_eq!(lmxb::encode(&lmxb::xml::from_str(&xml)?)?, bytes);
```

Build without the command line (`default-features = false`) to drop `clap`.

The format is described in [docs/FORMAT.md](docs/FORMAT.md).

## Testing

`cargo test` runs without game files. With `LMO_CLIENT` set, it also round-trips every LMXB
resource in that install.

## License

MIT
