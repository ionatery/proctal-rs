//! Document importers: PDF, DOCX, plain text / Markdown (A1b).
//!
//! Ported from `DocumentImporter.cs`: size and page limits, a "no useful text" check for
//! scanned files, and the same text-only DOCX reading (`word/document.xml` paragraphs).
//! The result is plain text the user can edit. Importing is CPU/IO heavy: call it from
//! `spawn_blocking`.

use std::io::{Cursor, Read};
use std::path::Path;

use quick_xml::events::Event;
use quick_xml::Reader;
use uuid::Uuid;

use crate::{ContextDocument, DocKind, ProctalError, Result};

/// Largest document accepted (file or pasted bytes). The UI shows the same limit.
pub const MAX_DOC_BYTES: usize = 10 * 1024 * 1024;
/// Cap on the expanded `word/document.xml` of a DOCX (zip-bomb guard).
const MAX_EXPANDED_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_TEXT_CHARS: usize = 150_000;
/// Minimum letters for the text to count as useful (guards against scanned PDFs).
const MIN_LETTERS: usize = 12;

fn err(msg: impl Into<String>) -> ProctalError {
    ProctalError::Import(msg.into())
}

/// Resume / CV -> Resume; job / JD / description -> JobDescription; anything else Notes.
pub fn guess_kind(name: &str) -> DocKind {
    let n = name.to_lowercase();
    if n.contains("resume") || n.contains("résumé") || n.contains("cv") {
        DocKind::Resume
    } else if n.contains("job") || n.contains("jd") || n.contains("description") {
        DocKind::JobDescription
    } else {
        DocKind::Notes
    }
}

/// Reads `path` and returns a new document of `kind`, titled by the file name.
#[cfg(test)]
fn import_file(path: &Path, kind: DocKind) -> Result<ContextDocument> {
    let meta = std::fs::metadata(path).map_err(|e| err(format!("can't read the file ({e})")))?;
    if meta.len() > MAX_DOC_BYTES as u64 {
        return Err(err("files must be smaller than 10 MB"));
    }
    let bytes = std::fs::read(path).map_err(|e| err(format!("can't read the file ({e})")))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "document".into());
    import_bytes(&name, &bytes, kind)
}

/// Imports bytes already in memory (drag and drop), titled `name`.
pub fn import_bytes(name: &str, bytes: &[u8], kind: DocKind) -> Result<ContextDocument> {
    let text = extract_text(name, bytes)?;
    Ok(ContextDocument {
        id: Uuid::new_v4(),
        title: name.to_string(),
        kind,
        text,
        imported_at: crate::store::now_ms(),
    })
}

/// Extracts the text for a file called `name` (the extension picks the format).
pub fn extract_text(name: &str, bytes: &[u8]) -> Result<String> {
    if bytes.len() > MAX_DOC_BYTES {
        return Err(err("files must be smaller than 10 MB"));
    }
    let ext = Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let raw = match ext.as_str() {
        "txt" | "md" | "markdown" => String::from_utf8_lossy(bytes).into_owned(),
        "docx" => docx_text(bytes)?,
        "pdf" => pdf_text(bytes)?,
        _ => return Err(err("choose a PDF, DOCX, TXT or Markdown file")),
    };
    let text = tidy(&raw);
    if text.chars().filter(|c| c.is_alphabetic()).count() < MIN_LETTERS {
        return Err(err(
            "no useful text was found; this may be a scanned document",
        ));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(err("this document is too long; import a focused extract"));
    }
    Ok(text)
}

/// Normalises newlines, trims trailing spaces and collapses runs of blank lines.
fn tidy(raw: &str) -> String {
    let raw = raw
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut out = String::with_capacity(raw.len());
    let mut blank = 0;
    for line in raw.lines() {
        let line = line.trim_end();
        if line.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim().to_string()
}

fn pdf_text(bytes: &[u8]) -> Result<String> {
    // pdf-extract can panic on malformed files; contain that.
    let bytes = bytes.to_vec();
    std::panic::catch_unwind(move || pdf_extract::extract_text_from_mem(&bytes))
        .map_err(|_| err("this PDF is damaged or uses an unsupported feature"))?
        .map_err(|e| err(format!("couldn't read this PDF ({e})")))
}

fn docx_text(bytes: &[u8]) -> Result<String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|_| err("this isn't a valid DOCX file"))?;
    let entry = zip
        .by_name("word/document.xml")
        .map_err(|_| err("this DOCX has no document content"))?;
    if entry.size() > MAX_EXPANDED_BYTES {
        return Err(err("the DOCX is too large when expanded"));
    }
    let mut xml = String::new();
    entry
        .take(MAX_EXPANDED_BYTES)
        .read_to_string(&mut xml)
        .map_err(|_| err("this DOCX has unreadable content"))?;
    docx_xml_text(&xml)
}

/// Paragraph text of a `word/document.xml`: runs of `w:t`, tabs and line breaks joined,
/// one line per `w:p`.
fn docx_xml_text(xml: &str) -> Result<String> {
    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    let mut in_text = false;
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => match e.local_name().as_ref() {
                "t" => in_text = true,
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Ok(Event::Empty(e)) => match e.local_name().as_ref() {
                "tab" => out.push('\t'),
                "br" | "cr" => out.push('\n'),
                _ => {}
            },
            Ok(Event::End(e)) => match e.local_name().as_ref() {
                "t" => in_text = false,
                "p" => out.push('\n'),
                _ => {}
            },
            Ok(Event::Text(t)) if in_text => {
                out.push_str(&t);
            }
            Ok(Event::GeneralRef(r)) if in_text => {
                if let Ok(Some(c)) = r.resolve_char_ref() {
                    out.push(c);
                } else {
                    match &*r {
                        "amp" => out.push('&'),
                        "lt" => out.push('<'),
                        "gt" => out.push('>'),
                        "quot" => out.push('"'),
                        "apos" => out.push('\''),
                        _ => {}
                    }
                }
            }
            Ok(Event::CData(t)) if in_text => {
                out.push_str(&t.into_inner());
            }
            Ok(Event::Eof) => break,
            Err(_) => return Err(err("this DOCX has unreadable content")),
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn imports_text_and_markdown() {
        let d = import_file(&fixture("sample.txt"), DocKind::Resume).unwrap();
        assert_eq!(d.title, "sample.txt");
        assert!(d.text.starts_with("Jane Doe\nSenior Rust engineer"));
        let m = import_file(&fixture("sample.md"), DocKind::Notes).unwrap();
        assert!(m.text.contains("Kubernetes migration") && m.kind == DocKind::Notes);
    }

    #[test]
    fn imports_docx_paragraphs_entities_and_tabs() {
        let d = import_file(&fixture("sample.docx"), DocKind::Resume).unwrap();
        assert_eq!(
            d.text,
            "Jane Doe\nStaff engineer at Acme & Sons\nSkills:\tRust, Kubernetes"
        );
    }

    #[test]
    fn guesses_kind_from_file_name() {
        assert_eq!(guess_kind("Jane_Resume.pdf"), DocKind::Resume);
        assert_eq!(guess_kind("my-CV.docx"), DocKind::Resume);
        assert_eq!(
            guess_kind("Senior job posting.txt"),
            DocKind::JobDescription
        );
        assert_eq!(guess_kind("notes.md"), DocKind::Notes);
    }

    #[test]
    fn oversized_documents_are_rejected() {
        let big = vec![b'a'; MAX_DOC_BYTES + 1];
        assert!(
            matches!(extract_text("a.txt", &big), Err(ProctalError::Import(m)) if m.contains("10 MB"))
        );
    }

    /// F1: a damaged PDF must come back as an error, never a panic (the release profile must
    /// not abort on panic for `catch_unwind` to work).
    #[test]
    fn truncated_pdf_is_an_error_not_a_crash() {
        let full = std::fs::read(fixture("sample.pdf")).unwrap();
        for cut in [full.len() / 2, full.len() / 4, 64] {
            match extract_text("cut.pdf", &full[..cut]) {
                Err(ProctalError::Import(_)) => {}
                Ok(t) => assert!(t.len() < full.len(), "unexpected text from a truncated PDF"),
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn imports_pdf_text() {
        let d = import_file(&fixture("sample.pdf"), DocKind::JobDescription).unwrap();
        assert!(d.text.contains("senior Rust engineer"), "{:?}", d.text);
    }

    #[test]
    fn rejects_bad_inputs_with_import_errors() {
        for (name, bytes) in [
            ("a.exe", &b"MZ"[..]),
            ("a.docx", b"not a zip"),
            ("a.pdf", b"%PDF-garbage"),
            ("a.txt", b"hi"),
            ("a.txt", b""),
        ] {
            match extract_text(name, bytes) {
                Err(ProctalError::Import(_)) => {}
                other => panic!("{name}: {other:?}"),
            }
        }
        assert!(matches!(
            import_file(Path::new("does-not-exist.txt"), DocKind::Notes),
            Err(ProctalError::Import(_))
        ));
    }

    #[test]
    fn rejects_overlong_text_and_tidies_whitespace() {
        let long = "word ".repeat(40_000);
        assert!(
            matches!(extract_text("a.txt", long.as_bytes()), Err(ProctalError::Import(m)) if m.contains("too long"))
        );
        let t = extract_text(
            "a.txt",
            b"\xEF\xBB\xBFHello there world\r\n\r\n\r\n\r\nSecond paragraph  \r\n",
        )
        .unwrap();
        assert_eq!(t, "Hello there world\n\nSecond paragraph");
    }
}
