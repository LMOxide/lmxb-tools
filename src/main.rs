use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use lmxb::rdb::Rdb;
use lmxb::{Document, Node};

/// Convert LMXB, the binary XML of LEGO Minifigures Online, to and from XML or JSON, and pull
/// resources out of the client's RDB.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
enum Format {
    Xml,
    Json,
}

impl Format {
    fn ext(self) -> &'static str {
        match self {
            Format::Xml => "xml",
            Format::Json => "json",
        }
    }

    fn write(self, doc: &Document) -> String {
        match self {
            Format::Xml => lmxb::xml::to_string(doc),
            Format::Json => lmxb::json::to_string(doc),
        }
    }
}

#[derive(Subcommand)]
enum Cmd {
    /// LMXB (raw, .rdbres or IOz1) to XML or JSON
    Decode {
        /// Input file; stdin if omitted or "-"
        input: Option<PathBuf>,
        /// Output file; stdout if omitted
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(short, long, value_enum, default_value = "xml")]
        format: Format,
        /// Write each root to its own file in this folder (for merged resources)
        #[arg(long, conflicts_with = "output")]
        split: Option<PathBuf>,
    },
    /// XML or JSON to LMXB
    Encode {
        /// Input file; stdin if omitted or "-"
        input: Option<PathBuf>,
        /// Output file; stdout if omitted
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Input format; guessed from the extension, then from the first character
        #[arg(short, long, value_enum)]
        format: Option<Format>,
        /// Trim whitespace around XML text, like the client's own converter (for hand-indented
        /// files; output of `decode` never needs it)
        #[arg(long)]
        trim_text: bool,
    },
    /// Header and sizes of an LMXB file
    Info { input: Option<PathBuf> },
    /// Read resources from a client install
    Rdb {
        /// The client folder holding RDB/
        #[arg(long, env = "LMO_CLIENT")]
        client: PathBuf,
        /// The patch server's rdb-cache folder, for resources the install lacks
        #[arg(long, env = "LMO_RDB_CACHE")]
        cache: Option<PathBuf>,
        #[command(subcommand)]
        cmd: RdbCmd,
    },
}

#[derive(Subcommand)]
enum RdbCmd {
    /// Resource count per type
    Types,
    /// Ids of one type
    Ids { r#type: u32 },
    /// Write one resource body as stored (LMXB or otherwise)
    Get {
        r#type: u32,
        id: u32,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Decode one LMXB resource
    Decode {
        r#type: u32,
        id: u32,
        #[arg(short, long)]
        output: Option<PathBuf>,
        #[arg(short, long, value_enum, default_value = "xml")]
        format: Format,
    },
    /// Decode every LMXB resource into OUT/<type>/<id>.xml
    Export {
        out: PathBuf,
        /// Only these types (repeatable); default: every type
        #[arg(short, long = "type")]
        types: Vec<u32>,
        #[arg(short, long, value_enum, default_value = "xml")]
        format: Format,
    },
    /// Check that every LMXB resource decodes and re-encodes to the same bytes, directly and
    /// through XML and JSON
    Verify {
        #[arg(short, long = "type")]
        types: Vec<u32>,
    },
}

fn read_input(p: &Option<PathBuf>) -> Result<Vec<u8>> {
    match p.as_deref() {
        None => read_stdin(),
        Some(p) if p == Path::new("-") => read_stdin(),
        Some(p) => std::fs::read(p).with_context(|| format!("reading {}", p.display())),
    }
}

fn read_stdin() -> Result<Vec<u8>> {
    let mut b = Vec::new();
    std::io::stdin().read_to_end(&mut b)?;
    Ok(b)
}

fn write_output(p: &Option<PathBuf>, b: &[u8]) -> Result<()> {
    match p {
        Some(p) => {
            if let Some(dir) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(p, b).with_context(|| format!("writing {}", p.display()))
        }
        None => {
            let mut out = std::io::stdout().lock();
            out.write_all(b)?;
            out.flush()?;
            Ok(())
        }
    }
}

fn decode(bytes: &[u8]) -> Result<Document> {
    let body = lmxb::unwrap(bytes)?;
    Ok(lmxb::decode(&body)?)
}

/// A file name for one root of a split document: its index, plus its ExternalID and name.
fn split_name(i: usize, n: &Node, ext: &str) -> String {
    let label = match n {
        // Roots of merged resources carry the individual resource id as ExternalID.
        Node::Element(e) => ["ExternalID", "name", "id"]
            .iter()
            .filter_map(|k| e.attr(k).filter(|v| !v.is_empty()))
            .collect::<Vec<_>>()
            .join("-")
            .chars()
            .take(80)
            .collect::<String>(),
        Node::Text(_) => "text".to_owned(),
    };
    let label: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "-_.".contains(c) { c } else { '_' })
        .collect();
    if label.is_empty() { format!("{i:04}.{ext}") } else { format!("{i:04}-{label}.{ext}") }
}

fn verify(rdb: &Rdb, types: &[u32]) -> Result<bool> {
    let (mut ok, mut bad, mut skipped) = (0usize, 0usize, 0usize);
    for &(t, id) in rdb.index.keys() {
        if !types.is_empty() && !types.contains(&t) {
            continue;
        }
        let Ok(body) = rdb.body(t, id) else {
            skipped += 1;
            continue;
        };
        if !lmxb::is_lmxb(&body) {
            continue;
        }
        let check = || -> Result<()> {
            let doc = lmxb::decode(&body)?;
            if lmxb::encode(&doc)? != body {
                bail!("re-encoding changes the bytes");
            }
            let x = lmxb::xml::from_str(&lmxb::xml::to_string(&doc))?;
            if x != doc {
                bail!("XML round trip changes the document");
            }
            let j = lmxb::json::from_str(&lmxb::json::to_string(&doc))?;
            if j != doc {
                bail!("JSON round trip changes the document");
            }
            Ok(())
        };
        match check() {
            Ok(()) => ok += 1,
            Err(e) => {
                bad += 1;
                eprintln!("{t}/{id}: {e:#}");
            }
        }
    }
    println!("{ok} LMXB resources round-trip exactly, {bad} differ, {skipped} resources of any type not available locally");
    Ok(bad == 0)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Decode { input, output, format, split } => {
            let doc = decode(&read_input(&input)?)?;
            match split {
                Some(dir) => {
                    std::fs::create_dir_all(&dir)?;
                    for (i, r) in doc.roots.iter().enumerate() {
                        let one = Document { roots: vec![r.clone()] };
                        std::fs::write(dir.join(split_name(i, r, format.ext())), format.write(&one))?;
                    }
                    eprintln!("wrote {} files to {}", doc.roots.len(), dir.display());
                }
                None => write_output(&output, format.write(&doc).as_bytes())?,
            }
        }
        Cmd::Encode { input, output, format, trim_text } => {
            let b = read_input(&input)?;
            let text = String::from_utf8(b).context("input is not UTF-8")?;
            let format = format
                .or_else(|| match input.as_ref()?.extension()?.to_str()? {
                    "json" => Some(Format::Json),
                    "xml" => Some(Format::Xml),
                    _ => None,
                })
                .unwrap_or(if text.trim_start().starts_with('{') { Format::Json } else { Format::Xml });
            let doc = match format {
                Format::Xml => lmxb::xml::from_str_with(&text, lmxb::xml::ReadOptions { trim_text })?,
                Format::Json => lmxb::json::from_str(&text)?,
            };
            write_output(&output, &lmxb::encode(&doc)?)?;
        }
        Cmd::Info { input } => {
            let b = read_input(&input)?;
            let body = lmxb::unwrap(&b)?;
            let i = lmxb::info(&body)?;
            println!("{} bytes, {} roots, {} nodes, {} attributes, {} bytes of strings", body.len(), i.roots, i.nodes, i.attrs, i.pool_bytes);
        }
        Cmd::Rdb { client, cache, cmd } => {
            let rdb = Rdb::open(client, cache)?;
            match cmd {
                RdbCmd::Types => {
                    for (t, n) in rdb.types() {
                        println!("{t}\t{n}");
                    }
                }
                RdbCmd::Ids { r#type } => {
                    let ids: Vec<String> = rdb.ids(r#type).map(|i| i.to_string()).collect();
                    println!("{}", ids.join(" "));
                }
                RdbCmd::Get { r#type, id, output } => write_output(&output, &rdb.body(r#type, id)?)?,
                RdbCmd::Decode { r#type, id, output, format } => {
                    let doc = decode(&rdb.body(r#type, id)?)?;
                    write_output(&output, format.write(&doc).as_bytes())?;
                }
                RdbCmd::Export { out, types, format } => {
                    let (mut n, mut missing) = (0usize, 0usize);
                    for &(t, id) in rdb.index.keys() {
                        if !types.is_empty() && !types.contains(&t) {
                            continue;
                        }
                        let Ok(body) = rdb.body(t, id) else {
                            missing += 1;
                            continue;
                        };
                        if !lmxb::is_lmxb(&body) {
                            continue;
                        }
                        let doc = lmxb::decode(&body).with_context(|| format!("{t}/{id}"))?;
                        let dir = out.join(t.to_string());
                        std::fs::create_dir_all(&dir)?;
                        std::fs::write(dir.join(format!("{id}.{}", format.ext())), format.write(&doc))?;
                        n += 1;
                    }
                    eprintln!("wrote {n} LMXB resources to {} ({missing} resources of any type not available locally)", out.display());
                }
                RdbCmd::Verify { types } => {
                    if !verify(&rdb, &types)? {
                        std::process::exit(1);
                    }
                }
            }
        }
    }
    Ok(())
}
