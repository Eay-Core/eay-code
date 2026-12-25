//! Reads and writes files so that nothing changes that the user did not change: the encoding,
//! the line ends and the end of the file stay as they were.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{self, Read};
use std::path::Path;

/// Files over this size are read-only.
const MAX_EDIT: u64 = 10 * 1024 * 1024;
/// Not more than this of a file is read.
const MAX_READ: u64 = 50 * 1024 * 1024;
const MAX_HEX: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Utf8,
    /// With the mark at the start that some Windows programs write.
    Utf8Mark,
    Utf16Little,
    Utf16Big,
}

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Mark => "UTF-8 with BOM",
            Self::Utf16Little => "UTF-16 LE",
            Self::Utf16Big => "UTF-16 BE",
        }
    }
}

/// How the text of a file is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Format {
    pub encoding: Encoding,
    /// Lines end with `\r\n`. In a file that mixes both, `\r` stays a part of the line.
    pub crlf: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Loaded {
    pub lines: Vec<String>,
    pub format: Format,
    /// Names what is on disk, to notice changes.
    pub print: u64,
    /// Why the file cannot be edited.
    pub read_only: Option<String>,
}

pub fn print_of(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub fn load(path: &Path) -> io::Result<Loaded> {
    let size = fs::metadata(path)?.len();
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_READ)
        .read_to_end(&mut bytes)?;
    let print = print_of(&bytes);
    let locked = |lines, reason: &str| Loaded {
        lines,
        format: Format::default(),
        print,
        read_only: Some(reason.to_string()),
    };
    let Some((text, encoding)) = decode(&bytes) else {
        return Ok(if bytes.contains(&0) {
            locked(hex(&bytes), "Binary file, read-only")
        } else {
            let text = String::from_utf8_lossy(&bytes);
            let lines = text.lines().map(str::to_string).collect();
            locked(lines, "Unknown encoding, read-only")
        });
    };
    let breaks = text.matches('\n').count();
    let crlf = breaks > 0 && text.matches("\r\n").count() == breaks;
    let lines = text
        .split('\n')
        .map(|line| {
            let line = if crlf {
                line.strip_suffix('\r').unwrap_or(line)
            } else {
                line
            };
            line.to_string()
        })
        .collect();
    let read_only = if size > MAX_READ {
        Some("Only the first 50 MB, read-only".to_string())
    } else if size > MAX_EDIT {
        Some("Large file, read-only".to_string())
    } else {
        None
    };
    Ok(Loaded {
        lines,
        format: Format { encoding, crlf },
        print,
        read_only,
    })
}

fn decode(bytes: &[u8]) -> Option<(String, Encoding)> {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units = bytes.chunks_exact(2).map(|pair| read([pair[0], pair[1]]));
        let text = char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .ok();
        text.filter(|text| bytes.len().is_multiple_of(2) && !text.contains('\0'))
    };
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let text = String::from_utf8(rest.to_vec()).ok()?;
        return (!text.contains('\0')).then_some((text, Encoding::Utf8Mark));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some((wide(rest, u16::from_le_bytes)?, Encoding::Utf16Little));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some((wide(rest, u16::from_be_bytes)?, Encoding::Utf16Big));
    }
    if bytes.contains(&0) {
        return None;
    }
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        // The end of a file that was not read to its end may be half a character.
        Err(err) if err.error_len().is_none() && bytes.len() as u64 == MAX_READ => {
            std::str::from_utf8(&bytes[..err.valid_up_to()]).ok()?
        }
        Err(_) => return None,
    };
    Some((text.to_string(), Encoding::Utf8))
}

fn hex(bytes: &[u8]) -> Vec<String> {
    let shown = &bytes[..bytes.len().min(MAX_HEX)];
    let mut lines: Vec<String> = shown
        .chunks(16)
        .enumerate()
        .map(|(row, chunk)| {
            let codes: String = chunk.iter().map(|byte| format!("{byte:02x} ")).collect();
            let text: String = chunk
                .iter()
                .map(|byte| match byte {
                    b' '..=b'~' => *byte as char,
                    _ => '.',
                })
                .collect();
            format!("{:08x}  {codes:<48} {text}", row * 16)
        })
        .collect();
    if bytes.len() > MAX_HEX {
        lines.push("…".into());
    }
    lines
}

pub fn encode(lines: &[String], format: Format) -> Vec<u8> {
    let text = lines.join(if format.crlf { "\r\n" } else { "\n" });
    let wide = |mark: [u8; 2], write: fn(u16) -> [u8; 2]| {
        let units = text.encode_utf16().flat_map(write);
        mark.into_iter().chain(units).collect()
    };
    match format.encoding {
        Encoding::Utf8 => text.into_bytes(),
        Encoding::Utf8Mark => [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
        Encoding::Utf16Little => wide([0xFF, 0xFE], u16::to_le_bytes),
        Encoding::Utf16Big => wide([0xFE, 0xFF], u16::to_be_bytes),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SaveError {
    /// The file is not what it was when it was read.
    Changed,
    Failed(String),
}

/// Writes the file, unless someone else changed it. `known` is the print of the file as it was
/// read, or `None` when there should be no file. Returns the print of the new file.
///
/// The file itself is written, and not swapped for a new one, so that links, permissions and
/// other properties stay. The unsaved text is also in a draft until this has worked.
pub fn save(path: &Path, bytes: &[u8], known: Option<u64>) -> Result<u64, SaveError> {
    let failed = |err: io::Error| SaveError::Failed(err.to_string());
    let on_disk = match fs::File::open(path) {
        Ok(file) => {
            let mut old = Vec::new();
            file.take(MAX_READ).read_to_end(&mut old).map_err(failed)?;
            Some(print_of(&old))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(failed(err)),
    };
    // A file that is gone cannot lose anything.
    if on_disk.is_some() && on_disk != known {
        return Err(SaveError::Changed);
    }
    fs::write(path, bytes).map_err(failed)?;
    Ok(print_of(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &[u8]) -> Loaded {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        fs::write(&path, bytes).unwrap();
        load(&path).unwrap()
    }

    #[test]
    fn files_are_written_back_byte_for_byte() {
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let utf16: Vec<u8> = wide("\u{feff}é\r\n👍");
        for bytes in [
            &b""[..],
            b"a",
            b"a\n",
            b"a\r\nb\r\n",
            b"a\r\nb",
            b"mixed\r\nends\nhere\r\n",
            b"old\rmac",
            b"\n\n",
            b"\xEF\xBB\xBFmark\r\n",
            "tab\té日本👍\n".as_bytes(),
            &utf16,
        ] {
            let loaded = read(bytes);
            assert_eq!(loaded.read_only, None);
            assert_eq!(encode(&loaded.lines, loaded.format), bytes);
        }
        assert_eq!(read(b"a\r\nb").lines, ["a", "b"]);
        assert_eq!(read(&utf16).format.encoding, Encoding::Utf16Little);
    }

    #[test]
    fn files_that_would_be_damaged_are_read_only() {
        let binary = read(b"MZ\0\x01");
        assert!(binary.read_only.unwrap().starts_with("Binary"));
        assert!(binary.lines[0].starts_with("00000000  4d 5a 00 01 "));
        assert!(binary.lines[0].ends_with(" MZ.."));
        let latin = read(b"caf\xE9\n");
        assert!(latin.read_only.unwrap().starts_with("Unknown"));
        let large = read(&b"0123456789abcde\n".repeat(700_000));
        assert!(large.read_only.unwrap().starts_with("Large"));
        assert_eq!(large.lines.len(), 700_001);
    }

    #[test]
    fn a_file_that_changed_on_disk_is_not_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let known = load(&path).unwrap().print;
        let known = save(&path, b"two", Some(known)).unwrap();
        fs::write(&path, "theirs").unwrap();
        assert_eq!(save(&path, b"mine", Some(known)), Err(SaveError::Changed));
        assert_eq!(save(&path, b"mine", None), Err(SaveError::Changed));
        assert_eq!(fs::read(&path).unwrap(), b"theirs");
        fs::remove_file(&path).unwrap();
        save(&path, b"mine", Some(known)).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"mine");
    }
}
