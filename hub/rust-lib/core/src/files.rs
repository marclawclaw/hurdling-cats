//! Files that people send and save, as they are: nothing in them is read, and none is opened.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hurdling_cats_interface::contract::{Code, Error, NewFile, Result};
use std::io::Read;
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
    let too_large = |bytes| Error::new(Code::Invalid, format!("files can have {} here, and this one has {}", size(most), size(bytes)));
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

/// Replaces what is there: the person was asked when they chose the name.
pub fn save(path: &Path, file: &[u8]) -> Result<()> {
    std::fs::write(path, file).map_err(|e| Error::new(Code::Failed, format!("can't write the file: {e}")))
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
        save(&dir.join("copy"), &read(&file.data).unwrap()).unwrap();
        assert_eq!(std::fs::read(dir.join("copy")).unwrap(), b"Mia\0\xff");
        let refused = to_send(&path, 4).unwrap_err();
        assert_eq!((refused.code, refused.message.as_str()), (Code::Invalid, "files can have 4 bytes here, and this one has 5 bytes"));
        std::fs::write(&path, "").unwrap();
        assert_eq!(to_send(&path, 4).unwrap_err().code, Code::Invalid);
        assert_eq!(to_send(&dir, 4).unwrap_err().code, Code::Invalid);
        assert_eq!(to_send(&dir.join("none"), 4).unwrap_err().code, Code::NotFound);
        assert_eq!(save(&dir, b"x").unwrap_err().code, Code::Failed);
        assert_eq!(read("not base64").unwrap_err().code, Code::Failed);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sizes() {
        assert_eq!([size(7), size(40 << 10), size(40_961), size(5 << 20)], ["7 bytes", "40 KB", "41 KB", "5.0 MB"]);
    }
}
