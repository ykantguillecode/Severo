//! Salas sequence sessions (`.grsx`): a ZIP with a manifest and one JSON per
//! document. Severo reads and creates them; Salas remains the only editor.

use std::fs::File;
use std::io::{Read, Write};
use std::ops::Range;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zip::write::SimpleFileOptions;
use zip::{ZipArchive, ZipWriter};

use crate::inventory::model::Reagent;
use crate::lab::{Id, Lab};
use crate::stocks::model::{Stock, StockKind};

const MANIFEST: &str = "manifest.json";
const MAX_ENTRY: u64 = 256 << 20;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SalasLink {
    /// File name inside `attachments/`.
    pub file: String,
    pub document: u32,
    pub uid: Option<String>,
    /// Shown when the file is missing.
    pub summary: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct SalasDoc {
    pub sequence: Sequence,
    pub primers: Vec<Primer>,
    pub uid: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Sequence {
    pub name: String,
    pub description: String,
    pub kind: String,
    pub topology: String,
    pub residues: String,
    pub features: Vec<Feature>,
    pub meta: Meta,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Feature {
    pub name: String,
    pub kind: String,
    pub strand: String,
    /// 0-based, half-open.
    pub ranges: Vec<Range<usize>>,
    pub qualifiers: Vec<(String, String)>,
}

impl Feature {
    /// 1-based, as Salas shows it.
    pub fn position(&self) -> String {
        self.ranges
            .iter()
            .map(|r| format!("{}..{}", r.start.saturating_add(1), r.end))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Primer {
    pub name: String,
    pub sequence: String,
    pub tail_len: usize,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub accession: String,
    pub comment: String,
    pub host: String,
}

#[derive(Deserialize)]
struct Stored {
    data: SalasDoc,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Manifest {
    format: String,
    version: u32,
    documents: Vec<DocumentRef>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct DocumentRef {
    entry: String,
}

fn entry_name(index: usize) -> String {
    format!("documents/document-{index:04}.json")
}

fn open(path: &Path) -> Result<ZipArchive<File>, String> {
    let file = File::open(path).map_err(|e| format!("Could not open the file: {e}"))?;
    ZipArchive::new(file).map_err(|_| "Not a Salas session: it is not a ZIP file.".to_owned())
}

fn text(zip: &mut ZipArchive<File>, name: &str) -> Result<String, String> {
    let entry = zip
        .by_name(name)
        .map_err(|_| format!("Not a Salas session: {name} is missing."))?;
    let mut out = String::new();
    entry
        .take(MAX_ENTRY + 1)
        .read_to_string(&mut out)
        .map_err(|e| format!("Could not read {name}: {e}"))?;
    if out.len() as u64 > MAX_ENTRY {
        return Err(format!("{name} is larger than 256 MB."));
    }
    Ok(out)
}

/// The number of documents of a session this version understands.
fn documents(zip: &mut ZipArchive<File>) -> Result<usize, String> {
    let manifest: Manifest = serde_json::from_str(&text(zip, MANIFEST)?)
        .map_err(|e| format!("The session manifest is not valid: {e}"))?;
    if !["genotools-session", "gene-rs-session"].contains(&manifest.format.as_str()) {
        return Err("Not a Salas session: unknown format.".to_owned());
    }
    if manifest.version > 1 {
        return Err("This session comes from a newer Salas. Update Severo.".to_owned());
    }
    let by_position = manifest
        .documents
        .iter()
        .enumerate()
        .all(|(i, d)| d.entry == entry_name(i));
    if manifest.documents.is_empty() || !by_position {
        return Err("The session manifest lists no readable documents.".to_owned());
    }
    Ok(manifest.documents.len())
}

/// The documents of the session at `path`. Nothing is extracted to disk.
pub fn read(path: &Path) -> Result<Vec<SalasDoc>, String> {
    let mut zip = open(path)?;
    (0..documents(&mut zip)?)
        .map(|i| {
            serde_json::from_str::<Stored>(&text(&mut zip, &entry_name(i))?)
                .map(|stored| stored.data)
                .map_err(|e| format!("Document {} is not valid: {e}", i + 1))
        })
        .collect()
}

#[derive(Default)]
pub struct NewDoc {
    pub name: String,
    pub description: String,
    pub residues: String,
    pub circular: bool,
    pub host: String,
    pub comment: String,
    pub primers: Vec<Primer>,
}

/// Writes beside `path` and renames over it, so a failure leaves the old file.
fn replace(
    path: &Path,
    add: impl FnOnce(&mut ZipWriter<File>) -> zip::result::ZipResult<()>,
) -> Result<(), String> {
    let tmp = path.with_extension("grsx.tmp");
    let written = (|| {
        let mut zip = ZipWriter::new(File::create(&tmp)?);
        add(&mut zip)?;
        zip.finish()?.sync_all()?;
        std::fs::rename(&tmp, path)?;
        zip::result::ZipResult::Ok(())
    })();
    written.map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not write the Salas file: {e}")
    })
}

fn put(zip: &mut ZipWriter<File>, name: &str, value: &Value) -> zip::result::ZipResult<()> {
    zip.start_file(name, SimpleFileOptions::default())?;
    zip.write_all(format!("{value:#}").as_bytes())?;
    Ok(())
}

/// A new session holding `docs`.
pub fn write(path: &Path, docs: &[NewDoc]) -> Result<(), String> {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let refs: Vec<Value> = (0..docs.len())
        .map(|i| json!({ "id": format!("document-{i:04}"), "entry": entry_name(i) }))
        .collect();
    let manifest = json!({
        "format": "genotools-session", "version": 1,
        "created_at": now, "modified_at": now, "application": "Severo",
        "documents": refs, "active_document": 0,
    });
    replace(path, |zip| {
        put(zip, MANIFEST, &manifest)?;
        for (i, doc) in docs.iter().enumerate() {
            let rna = doc.residues.contains(['u', 'U']);
            let primers: Vec<Value> = doc.primers.iter().map(|p| json!(p)).collect();
            let value = json!({
                "data": {
                    "sequence": {
                        "name": doc.name, "description": doc.description,
                        "kind": if rna { "Rna" } else { "Dna" },
                        "topology": if doc.circular { "Circular" } else { "Linear" },
                        "residues": doc.residues, "features": [],
                        "meta": { "host": doc.host, "comment": doc.comment },
                    },
                    "primers": primers,
                },
                "storage": {},
            });
            put(zip, &entry_name(i), &value)?;
        }
        Ok(())
    })
}

/// Makes every document save back to `path`. Salas restores `save_path` from
/// inside the file, so a copy would otherwise be saved over the original.
/// Everything else is kept, including what Severo does not know.
pub fn adopt(path: &Path) -> Result<(), String> {
    let full = std::path::absolute(path).map_err(|e| e.to_string())?;
    let target = json!(full);
    let mut zip = open(path)?;
    let mut changed = Vec::new();
    for i in 0..documents(&mut zip)? {
        let name = entry_name(i);
        let mut doc: Value = serde_json::from_str(&text(&mut zip, &name)?)
            .map_err(|e| format!("Document {} is not valid: {e}", i + 1))?;
        let storage = doc
            .get_mut("storage")
            .and_then(Value::as_object_mut)
            .ok_or_else(|| format!("Document {} has no storage.", i + 1))?;
        if storage.get("save_path") != Some(&target) {
            storage.insert("save_path".to_owned(), target.clone());
            changed.push((name, doc));
        }
    }
    if changed.is_empty() {
        return Ok(());
    }
    replace(path, |out| {
        for i in 0..zip.len() {
            let entry = zip.by_index_raw(i)?;
            let name = entry.name()?;
            match changed.iter().find(|(n, _)| *n == name) {
                Some((n, doc)) => put(out, n, doc)?,
                None => out.raw_copy_file(entry)?,
            }
        }
        Ok(())
    })
}

/// The document a link points at: by `uid` first, then by position.
pub fn find<'a>(docs: &'a [SalasDoc], link: &SalasLink) -> Option<&'a SalasDoc> {
    docs.iter()
        .find(|d| link.uid.is_some() && d.uid == link.uid)
        .or_else(|| docs.get(link.document as usize))
}

fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub fn summary(doc: &SalasDoc) -> String {
    let s = &doc.sequence;
    let (unit, kind) = match s.kind.as_str() {
        "Rna" => ("nt", "RNA"),
        "Protein" => ("aa", "protein"),
        _ => ("bp", "DNA"),
    };
    format!(
        "{} {unit} {} {kind}, {}, {}",
        thousands(s.residues.len()),
        s.topology.to_lowercase(),
        count(s.features.len(), "feature"),
        count(doc.primers.len(), "primer"),
    )
}

pub fn is_plasmid(doc: &SalasDoc) -> bool {
    doc.sequence.kind == "Dna" && doc.sequence.topology == "Circular"
}

/// Antibiotics suggested by marker names, matched as whole words.
pub fn resistance(doc: &SalasDoc) -> String {
    const MARKERS: [(&str, &[&str]); 9] = [
        ("ampicillin", &["bla", "ampr"]),
        ("kanamycin/neomycin", &["nptii", "neo", "kanr"]),
        ("chloramphenicol", &["cat", "cmr"]),
        ("spectinomycin", &["aada", "specr"]),
        ("tetracycline", &["teta", "tetr"]),
        ("hygromycin", &["hph", "hygr"]),
        ("puromycin", &["pac", "puror"]),
        ("zeocin", &["ble", "bleor"]),
        ("blasticidin", &["bsd", "blastr"]),
    ];
    let mut words = Vec::new();
    for f in &doc.sequence.features {
        let qualifiers = f
            .qualifiers
            .iter()
            .filter(|(k, _)| k == "gene" || k == "product")
            .map(|(_, v)| v);
        for text in std::iter::once(&f.name).chain(qualifiers) {
            for word in text.split(|c: char| !c.is_alphanumeric()) {
                let word = word.to_lowercase();
                // TetR is also the repressor's operator and promoter.
                if word != "tetr" || f.kind == "CDS" {
                    words.push(word);
                }
            }
        }
    }
    MARKERS
        .iter()
        .filter(|(_, names)| names.iter().any(|n| words.iter().any(|w| w == n)))
        .map(|(drug, _)| *drug)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Puts `doc` into the stock `update`, or into a new one of `kind`. An update
/// fills blank fields only: what the user wrote stays.
pub fn into_stock(
    lab: &mut Lab,
    update: Option<Id>,
    kind: StockKind,
    doc: &SalasDoc,
    link: SalasLink,
) -> Id {
    let update = update.filter(|id| lab.stocks.iter().any(|s| s.id == *id));
    let id = update.unwrap_or_else(|| {
        let id = lab.new_id();
        lab.stocks.push(Stock {
            id,
            kind,
            ..Stock::default()
        });
        id
    });
    let s = &doc.sequence;
    let mut cds: Vec<&str> = Vec::new();
    for f in s.features.iter().filter(|f| f.kind == "CDS") {
        if !f.name.is_empty() && !cds.contains(&f.name.as_str()) {
            cds.push(&f.name);
        }
    }
    let accession = match s.meta.accession.as_str() {
        "" => String::new(),
        a => format!("Accession: {a}"),
    };
    let notes = [&s.description, &s.meta.comment, &accession]
        .into_iter()
        .filter(|t| !t.trim().is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if let Some(stock) = lab.stocks.iter_mut().find(|x| x.id == id) {
        let fill = |field: &mut String, value: String| {
            if field.trim().is_empty() {
                *field = value;
            }
        };
        fill(&mut stock.name, s.name.clone());
        fill(&mut stock.host, s.meta.host.clone());
        fill(&mut stock.resistance, resistance(doc));
        fill(&mut stock.genotype, cds.join(", "));
        fill(&mut stock.notes, notes);
        stock.salas = Some(link);
    }
    id
}

/// Adds the document's primers to the inventory, skipping those already there
/// with the same name and sequence. Returns how many were added.
pub fn add_primers(lab: &mut Lab, doc: &SalasDoc) -> usize {
    let mut added = 0;
    for primer in &doc.primers {
        let sequence = format!("Primer 5'→3': {}.", primer.sequence);
        if lab
            .reagents
            .iter()
            .any(|r| r.name == primer.name && r.notes.starts_with(&sequence))
        {
            continue;
        }
        let id = lab.new_id();
        lab.reagents.push(Reagent {
            id,
            name: primer.name.clone(),
            unit: "µL".to_owned(),
            notes: format!("{sequence} From «{}»", doc.sequence.name),
            ..Reagent::default()
        });
        added += 1;
    }
    added
}

/// A pasted FASTA or raw sequence without headers, digits and spaces.
pub fn parse_sequence(pasted: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut headers = 0;
    for line in pasted.lines().map(str::trim) {
        if line.starts_with('>') {
            headers += 1;
            if headers > 1 || !out.is_empty() {
                return Err("Paste one sequence only.".to_owned());
            }
            continue;
        }
        for c in line
            .chars()
            .filter(|c| !c.is_whitespace() && !c.is_ascii_digit())
        {
            if !"ACGTURYSWKMBDHVN".contains(c.to_ascii_uppercase()) {
                return Err(format!("“{c}” is not an IUPAC nucleotide letter."));
            }
            out.push(c);
        }
    }
    if out.is_empty() {
        return Err("Paste a sequence first.".to_owned());
    }
    Ok(out)
}

/// One primer per line: a name, a tab or spaces, the sequence.
pub fn parse_primers(pasted: &str) -> Result<Vec<Primer>, String> {
    pasted
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            let (name, sequence) = line
                .rsplit_once(char::is_whitespace)
                .ok_or_else(|| format!("“{line}” needs a name and a sequence."))?;
            Ok(Primer {
                name: name.trim().to_owned(),
                sequence: parse_sequence(sequence)?,
                tail_len: 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Written by Salas itself (`salas_session::save_session`).
    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/testdata/salas.grsx");

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("severo-salas-{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("a.grsx")
    }

    fn entries(path: &Path) -> Vec<(String, Value)> {
        let mut zip = open(path).unwrap();
        let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
        let mut out: Vec<_> = names
            .into_iter()
            .map(|n| {
                let value = serde_json::from_str(&text(&mut zip, &n).unwrap()).unwrap();
                (n, value)
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    #[test]
    fn a_session_from_salas_is_read() {
        let docs = read(Path::new(FIXTURE)).unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(
            summary(&docs[0]),
            "1,200 bp circular DNA, 2 features, 1 primer"
        );
        assert_eq!(docs[0].sequence.features[0].position(), "101..961");
        assert_eq!(docs[0].primers[0].name, "M13 fwd");
        assert_eq!(resistance(&docs[0]), "ampicillin");
    }

    #[test]
    fn adopt_changes_only_the_save_path() {
        let path = scratch("adopt");
        std::fs::copy(FIXTURE, &path).unwrap();
        let before = entries(&path);
        adopt(&path).unwrap();
        let mut after = entries(&path);
        let doc = &mut after
            .iter_mut()
            .find(|(n, _)| n == &entry_name(0))
            .unwrap()
            .1;
        assert_eq!(doc["storage"]["save_path"], json!(path));
        assert!(doc.get("workspace").is_some());
        assert!(doc["data"].get("parents").is_some());
        assert!(before.iter().any(|(n, _)| n.starts_with("ancestors/")));
        let original = before.iter().find(|(n, _)| n == &entry_name(0)).unwrap();
        doc["storage"]["save_path"] = original.1["storage"]["save_path"].clone();
        assert_eq!(before, after);
    }

    #[test]
    fn write_then_read() {
        let path = scratch("write");
        let doc = NewDoc {
            name: "pTest".into(),
            residues: parse_sequence(">x\n1 ACGT acgt\n").unwrap(),
            circular: true,
            host: "DH5a".into(),
            primers: parse_primers("fwd 1\tACG\n\nrev GGC").unwrap(),
            ..NewDoc::default()
        };
        write(&path, &[doc]).unwrap();
        let docs = read(&path).unwrap();
        assert_eq!(docs[0].sequence.residues, "ACGTacgt");
        assert_eq!(docs[0].sequence.meta.host, "DH5a");
        assert_eq!(docs[0].primers[0].name, "fwd 1");
        assert_eq!(docs[0].primers[1].sequence, "GGC");
        assert!(is_plasmid(&docs[0]));
        assert!(parse_sequence("ACGX").is_err());
        assert!(parse_sequence(">a\nA\n>b\nC").is_err());
    }

    #[test]
    fn bad_files_say_why() {
        let path = scratch("bad");
        std::fs::write(&path, b"not a zip").unwrap();
        assert!(read(&path).unwrap_err().contains("ZIP"));
        replace(&path, |zip| put(zip, "other.json", &json!({}))).unwrap();
        assert!(
            read(&path)
                .unwrap_err()
                .contains("manifest.json is missing")
        );
        replace(&path, |zip| {
            let m = json!({"format": "genotools-session", "version": 2});
            put(zip, MANIFEST, &m)
        })
        .unwrap();
        assert!(read(&path).unwrap_err().contains("newer"));
    }

    #[test]
    fn an_update_keeps_the_users_text_and_primers_are_not_repeated() {
        let docs = read(Path::new(FIXTURE)).unwrap();
        let mut lab = Lab::default();
        let id = into_stock(
            &mut lab,
            None,
            StockKind::Plasmid,
            &docs[0],
            SalasLink::default(),
        );
        assert_eq!(lab.stocks[0].genotype, "AmpR");
        lab.stocks[0].name = "My name".into();
        lab.stocks[0].genotype.clear();
        into_stock(
            &mut lab,
            Some(id),
            StockKind::Virus,
            &docs[0],
            SalasLink::default(),
        );
        assert_eq!(lab.stocks.len(), 1);
        assert_eq!(lab.stocks[0].name, "My name");
        assert_eq!(lab.stocks[0].genotype, "AmpR");
        assert_eq!(lab.stocks[0].kind, StockKind::Plasmid);
        assert_eq!(add_primers(&mut lab, &docs[0]), 1);
        assert_eq!(add_primers(&mut lab, &docs[0]), 0);
    }
}
