//! Files that people send and save, as they are: nothing in them is read, and none is opened.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hurdling_cats_interface::contract::{Code, Error, NewFile, Result};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;

/// The size as a person reads it.
fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}

pub fn to_send(path: &Path, most: u64) -> Result<NewFile> {
    let unreadable = |e: std::io::Error| Error::new(Code::NotFound, format!("can't read the file: {e}"));
    // Looked at before it is opened, which would wait for somebody to write in a pipe.
    let about = std::fs::metadata(path).map_err(unreadable)?;
    if !about.is_file() {
        return Err(Error::new(Code::Invalid, "not a file"));
    }
    let too_large = |bytes| Error::new(Code::Invalid, format!("files can be up to {} here, and this one is {}", size(most), size(bytes)));
    if about.len() > most {
        return Err(too_large(about.len()));
    }
    let mut file = Vec::new();
    std::fs::File::open(path).and_then(|f| f.take(most + 1).read_to_end(&mut file)).map_err(unreadable)?;
    match file.len() as u64 {
        0 => Err(Error::new(Code::Invalid, "the file is empty")),
        bytes if bytes > most => Err(too_large(bytes)),
        _ => Ok(NewFile {
            name: path.file_name().map_or("file".into(), |n| n.to_string_lossy().into_owned()),
            mime: "application/octet-stream".into(),
            duration_ms: None,
            data: STANDARD.encode(file),
        }),
    }
}

/// A recording, whose name says nothing of when it was made.
pub fn voice(file: &[u8], duration_ms: u32) -> NewFile {
    NewFile { name: "Voice message.ogg".into(), mime: "audio/ogg".into(), duration_ms: Some(duration_ms), data: STANDARD.encode(file) }
}

pub fn read(data: &str) -> Result<Vec<u8>> {
    STANDARD.decode(data).map_err(|_| Error::new(Code::Failed, "the file is damaged"))
}

/// Somebody else's name for a file, as one in the folder it is saved to: not hidden, and seen as what it is.
fn clean(name: &str) -> String {
    let hides =
        |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let name: String = name.chars().filter(|c| !hides(*c)).map(|c| if r#"/\:*?"<>|"#.contains(c) { '_' } else { c }).collect();
    let name = name.trim_start_matches(|c: char| c == '.' || c.is_whitespace()).trim_end();
    // Systems take 255 bytes. The end has what kind of file it is.
    let from = name.char_indices().map(|(at, _)| at).find(|at| name.len() - at <= 200).unwrap_or(0);
    if name.is_empty() { "file".into() } else { name[from..].into() }
}

/// Saves it under its name, or as "name (1)" and so on if that is taken. Answers the name.
pub fn save(folder: &Path, name: &str, file: &[u8]) -> Result<String> {
    let unwritable = |e: std::io::Error| Error::new(Code::Failed, format!("can't write the file: {e}"));
    std::fs::create_dir_all(folder).map_err(unwritable)?;
    let name = clean(name);
    let (stem, kind) = name.rfind('.').filter(|at| *at > 0).map_or((name.as_str(), ""), |at| name.split_at(at));
    for n in 0..1000 {
        let free = if n == 0 { name.clone() } else { format!("{stem} ({n}){kind}") };
        match std::fs::File::create_new(folder.join(&free)).and_then(|mut f| f.write_all(file)) {
            Ok(()) => return Ok(free),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(unwritable(e)),
        }
    }
    Err(Error::new(Code::Failed, "there are too many files with this name"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_goes_out_and_comes_back_as_it_is() {
        let dir = std::env::temp_dir().join(format!("hc-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("list of cats.txt");
        std::fs::write(&path, b"Mia\0\xff").unwrap();
        let file = to_send(&path, 5).unwrap();
        assert_eq!((file.name.as_str(), file.duration_ms), ("list of cats.txt", None));
        let saved = || save(&dir, &file.name, &read(&file.data).unwrap()).unwrap();
        assert_eq!([saved(), saved()], ["list of cats (1).txt", "list of cats (2).txt"]);
        assert_eq!(std::fs::read(dir.join("list of cats (2).txt")).unwrap(), b"Mia\0\xff");
        let refused = to_send(&path, 4).unwrap_err();
        assert_eq!((refused.code, refused.message.as_str()), (Code::Invalid, "files can be up to 4 bytes here, and this one is 5 bytes"));
        std::fs::write(&path, "").unwrap();
        assert_eq!(to_send(&path, 4).unwrap_err().code, Code::Invalid);
        assert_eq!(to_send(&dir, 4).unwrap_err().code, Code::Invalid);
        assert_eq!(to_send(&dir.join("none"), 4).unwrap_err().code, Code::NotFound);
        assert_eq!(save(&path, "x", b"x").unwrap_err().code, Code::Failed);
        assert_eq!(read("not base64").unwrap_err().code, Code::Failed);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_name_stays_in_the_folder_and_hides_nothing() {
        for (name, as_file) in [
            ("../../.bashrc", "_.._.bashrc"),
            (".profile", "profile"),
            ("/etc/passwd", "_etc_passwd"),
            ("invoice\u{202e}fdp.sh", "invoicefdp.sh"),
            ("  a\nb.txt ", "ab.txt"),
            ("..", "file"),
            ("Café 🐈.pdf", "Café 🐈.pdf"),
        ] {
            assert_eq!(clean(name), as_file);
        }
        let long = clean(&("ü".repeat(300) + ".txt"));
        assert!(long.len() <= 200 && long.ends_with("ü.txt"), "{long}");
    }

    #[test]
    fn sizes() {
        assert_eq!([size(7), size(40 << 10), size(40_961), size(5 << 20)], ["7 bytes", "40 KB", "41 KB", "5.0 MB"]);
    }
}
