const HEADER_SIZE: usize = 110;
pub const MAX_ARCHIVE_BYTES: usize = 16 * 1024 * 1024;
const MAX_ENTRIES: usize = 1024;
const MAX_PATH_BYTES: usize = 255;
const TYPE_MASK: u32 = 0o170000;
const TYPE_DIRECTORY: u32 = 0o040000;
const TYPE_FILE: u32 = 0o100000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InitramfsError {
    ArchiveTooLarge,
    Truncated,
    InvalidMagic,
    InvalidHex,
    InvalidName,
    UnsafePath,
    UnsupportedFileType,
    InvalidMetadata,
    TooManyEntries,
    DuplicatePath,
    MissingTrailer,
    TrailingData,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EntryKind {
    Directory,
    File,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootEnvironment {
    Live,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InitramfsEntry<'a> {
    pub path: &'a str,
    pub kind: EntryKind,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub modified_at: u32,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Initramfs<'a> {
    archive: &'a [u8],
    entry_count: usize,
}

#[derive(Clone, Copy)]
struct Record<'a> {
    entry: Option<InitramfsEntry<'a>>,
    next_offset: usize,
    is_trailer: bool,
}

impl<'a> Initramfs<'a> {
    pub fn open(archive: &'a [u8]) -> Result<Self, InitramfsError> {
        if archive.len() > MAX_ARCHIVE_BYTES {
            return Err(InitramfsError::ArchiveTooLarge);
        }

        let mut offset = 0;
        let mut entry_count = 0;
        loop {
            if offset == archive.len() {
                return Err(InitramfsError::MissingTrailer);
            }
            let record = parse_record(archive, offset)?;
            if record.is_trailer {
                if archive[record.next_offset..].iter().any(|byte| *byte != 0) {
                    return Err(InitramfsError::TrailingData);
                }
                return Ok(Self {
                    archive,
                    entry_count,
                });
            }

            if entry_count == MAX_ENTRIES {
                return Err(InitramfsError::TooManyEntries);
            }
            let entry = record.entry.ok_or(InitramfsError::InvalidMetadata)?;
            let mut prior_offset = 0;
            for _ in 0..entry_count {
                let prior = parse_record(archive, prior_offset)?;
                let prior_entry = prior.entry.ok_or(InitramfsError::InvalidMetadata)?;
                if prior_entry.path == entry.path {
                    return Err(InitramfsError::DuplicatePath);
                }
                prior_offset = prior.next_offset;
            }
            entry_count += 1;
            offset = record.next_offset;
        }
    }

    pub const fn entry_count(&self) -> usize {
        self.entry_count
    }

    pub fn entry(&self, index: usize) -> Option<InitramfsEntry<'a>> {
        if index >= self.entry_count {
            return None;
        }
        let mut offset = 0;
        for _ in 0..index {
            offset = parse_record(self.archive, offset).ok()?.next_offset;
        }
        let record = parse_record(self.archive, offset).ok()?;
        if record.is_trailer {
            return None;
        }
        record.entry
    }

    pub fn find(&self, path: &str) -> Option<InitramfsEntry<'a>> {
        if validate_path(path.as_bytes()).is_err() {
            return None;
        }
        let mut offset = 0;
        for _ in 0..self.entry_count {
            let record = parse_record(self.archive, offset).ok()?;
            let entry = record.entry?;
            if entry.path == path {
                return Some(entry);
            }
            offset = record.next_offset;
        }
        None
    }

    pub fn boot_environment(&self) -> Result<BootEnvironment, InitramfsError> {
        let entry = self
            .find("etc/nepos/boot.conf")
            .ok_or(InitramfsError::InvalidMetadata)?;
        if entry.kind != EntryKind::File || !entry.data.is_ascii() {
            return Err(InitramfsError::InvalidMetadata);
        }
        for required in [
            b"format=nepos-newc-v1".as_slice(),
            b"environment=live".as_slice(),
            b"root=initramfs".as_slice(),
            b"root_read_only=true".as_slice(),
        ] {
            if entry
                .data
                .split(|byte| *byte == b'\n')
                .filter(|line| *line == required)
                .count()
                != 1
            {
                return Err(InitramfsError::InvalidMetadata);
            }
        }
        Ok(BootEnvironment::Live)
    }
}

fn parse_record(bytes: &[u8], offset: usize) -> Result<Record<'_>, InitramfsError> {
    let header_end = offset
        .checked_add(HEADER_SIZE)
        .ok_or(InitramfsError::Truncated)?;
    let header = bytes
        .get(offset..header_end)
        .ok_or(InitramfsError::Truncated)?;
    if &header[..6] != b"070701" {
        return Err(InitramfsError::InvalidMagic);
    }

    let mut fields = [0u32; 13];
    for (index, field) in fields.iter_mut().enumerate() {
        let start = 6 + index * 8;
        *field = parse_hex(&header[start..start + 8])?;
    }
    if fields[7..11].iter().any(|field| *field != 0) || fields[12] != 0 {
        return Err(InitramfsError::InvalidMetadata);
    }

    let mode = fields[1];
    let uid = fields[2];
    let gid = fields[3];
    let link_count = fields[4];
    let modified_at = fields[5];
    let file_size = usize::try_from(fields[6]).map_err(|_| InitramfsError::Truncated)?;
    let name_size = usize::try_from(fields[11]).map_err(|_| InitramfsError::InvalidName)?;
    if name_size == 0 || name_size > MAX_PATH_BYTES + 11 {
        return Err(InitramfsError::InvalidName);
    }

    let name_end = header_end
        .checked_add(name_size)
        .ok_or(InitramfsError::Truncated)?;
    let name_with_nul = bytes
        .get(header_end..name_end)
        .ok_or(InitramfsError::Truncated)?;
    if name_with_nul.last() != Some(&0) || name_with_nul[..name_size - 1].contains(&0) {
        return Err(InitramfsError::InvalidName);
    }
    let name = &name_with_nul[..name_size - 1];
    let data_start = align4(name_end).ok_or(InitramfsError::Truncated)?;
    if bytes
        .get(name_end..data_start)
        .ok_or(InitramfsError::Truncated)?
        .iter()
        .any(|byte| *byte != 0)
    {
        return Err(InitramfsError::InvalidMetadata);
    }
    let data_end = data_start
        .checked_add(file_size)
        .ok_or(InitramfsError::Truncated)?;
    let data = bytes
        .get(data_start..data_end)
        .ok_or(InitramfsError::Truncated)?;
    let next_offset = align4(data_end).ok_or(InitramfsError::Truncated)?;
    if bytes
        .get(data_end..next_offset)
        .ok_or(InitramfsError::Truncated)?
        .iter()
        .any(|byte| *byte != 0)
    {
        return Err(InitramfsError::InvalidMetadata);
    }

    if name == b"TRAILER!!!" {
        if file_size != 0 {
            return Err(InitramfsError::InvalidMetadata);
        }
        return Ok(Record {
            entry: None,
            next_offset,
            is_trailer: true,
        });
    }

    let path = validate_path(name)?;
    if link_count == 0 {
        return Err(InitramfsError::InvalidMetadata);
    }
    let (kind, entry_link_count) = match mode & TYPE_MASK {
        TYPE_DIRECTORY if file_size == 0 => (EntryKind::Directory, link_count),
        TYPE_FILE if link_count == 1 => (EntryKind::File, link_count),
        TYPE_DIRECTORY | TYPE_FILE => return Err(InitramfsError::InvalidMetadata),
        _ => return Err(InitramfsError::UnsupportedFileType),
    };
    if entry_link_count == 0 {
        return Err(InitramfsError::InvalidMetadata);
    }

    Ok(Record {
        entry: Some(InitramfsEntry {
            path,
            kind,
            mode: mode & 0o7777,
            uid,
            gid,
            modified_at,
            data,
        }),
        next_offset,
        is_trailer: false,
    })
}

fn validate_path(path: &[u8]) -> Result<&str, InitramfsError> {
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || !path.is_ascii()
        || path[0] == b'/'
        || path.contains(&b'\\')
    {
        return Err(InitramfsError::UnsafePath);
    }
    if path
        .split(|byte| *byte == b'/')
        .any(|part| part.is_empty() || part == b"." || part == b"..")
    {
        return Err(InitramfsError::UnsafePath);
    }
    core::str::from_utf8(path).map_err(|_| InitramfsError::InvalidName)
}

fn parse_hex(bytes: &[u8]) -> Result<u32, InitramfsError> {
    if bytes.len() != 8 {
        return Err(InitramfsError::InvalidHex);
    }
    bytes.iter().try_fold(0u32, |value, byte| {
        let digit = match byte {
            b'0'..=b'9' => (byte - b'0') as u32,
            b'a'..=b'f' => (byte - b'a' + 10) as u32,
            b'A'..=b'F' => (byte - b'A' + 10) as u32,
            _ => return Err(InitramfsError::InvalidHex),
        };
        Ok((value << 4) | digit)
    })
}

fn align4(value: usize) -> Option<usize> {
    value.checked_add(3).map(|aligned| aligned & !3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy)]
    struct FixtureEntry<'a> {
        name: &'a str,
        mode: u32,
        data: &'a [u8],
        link_count: u32,
    }

    fn append_record(archive: &mut Vec<u8>, entry: FixtureEntry<'_>) {
        let name_size = entry.name.len() + 1;
        let fields = [
            1,
            entry.mode,
            0,
            0,
            entry.link_count,
            1_700_000_000,
            entry.data.len() as u32,
            0,
            0,
            0,
            0,
            name_size as u32,
            0,
        ];
        archive.extend_from_slice(b"070701");
        for field in fields {
            archive.extend_from_slice(format!("{field:08x}").as_bytes());
        }
        archive.extend_from_slice(entry.name.as_bytes());
        archive.push(0);
        while archive.len() % 4 != 0 {
            archive.push(0);
        }
        archive.extend_from_slice(entry.data);
        while archive.len() % 4 != 0 {
            archive.push(0);
        }
    }

    fn fixture(entries: &[FixtureEntry<'_>]) -> Vec<u8> {
        let mut archive = Vec::new();
        for entry in entries {
            append_record(&mut archive, *entry);
        }
        append_record(
            &mut archive,
            FixtureEntry {
                name: "TRAILER!!!",
                mode: 0,
                data: &[],
                link_count: 1,
            },
        );
        archive
    }

    #[test]
    fn reads_files_directories_and_metadata_without_copying_contents() {
        let archive = fixture(&[
            FixtureEntry {
                name: "etc",
                mode: TYPE_DIRECTORY | 0o755,
                data: &[],
                link_count: 2,
            },
            FixtureEntry {
                name: "etc/nepos/boot.conf",
                mode: TYPE_FILE | 0o640,
                data:
                    b"format=nepos-newc-v1\nenvironment=live\nroot=initramfs\nroot_read_only=true\n",
                link_count: 1,
            },
        ]);
        let fs = Initramfs::open(&archive).unwrap();
        assert_eq!(fs.entry_count(), 2);
        let directory = fs.find("etc").unwrap();
        assert_eq!(directory.kind, EntryKind::Directory);
        assert_eq!(directory.mode, 0o755);
        let file = fs.find("etc/nepos/boot.conf").unwrap();
        assert_eq!(file.kind, EntryKind::File);
        assert_eq!(file.mode, 0o640);
        assert_eq!(file.uid, 0);
        assert_eq!(file.gid, 0);
        assert_eq!(file.modified_at, 1_700_000_000);
        assert_eq!(
            file.data,
            b"format=nepos-newc-v1\nenvironment=live\nroot=initramfs\nroot_read_only=true\n"
        );
        assert_eq!(fs.boot_environment(), Ok(BootEnvironment::Live));
    }

    #[test]
    fn rejects_truncated_records_and_invalid_magic() {
        assert_eq!(Initramfs::open(b"070701"), Err(InitramfsError::Truncated));
        let mut archive = fixture(&[]);
        archive[0] = b'X';
        assert_eq!(Initramfs::open(&archive), Err(InitramfsError::InvalidMagic));
    }

    #[test]
    fn rejects_nonzero_newc_device_and_checksum_fields() {
        let mut archive = fixture(&[]);
        archive[6 + 7 * 8] = b'1';
        assert_eq!(
            Initramfs::open(&archive),
            Err(InitramfsError::InvalidMetadata)
        );

        let mut archive = fixture(&[]);
        archive[6 + 12 * 8] = b'1';
        assert_eq!(
            Initramfs::open(&archive),
            Err(InitramfsError::InvalidMetadata)
        );
    }

    #[test]
    fn rejects_traversal_duplicate_and_special_files() {
        let traversal = fixture(&[FixtureEntry {
            name: "etc/../shadow",
            mode: TYPE_FILE | 0o600,
            data: b"not allowed",
            link_count: 1,
        }]);
        assert_eq!(Initramfs::open(&traversal), Err(InitramfsError::UnsafePath));

        let duplicate = fixture(&[
            FixtureEntry {
                name: "etc/file",
                mode: TYPE_FILE | 0o644,
                data: b"first",
                link_count: 1,
            },
            FixtureEntry {
                name: "etc/file",
                mode: TYPE_FILE | 0o644,
                data: b"second",
                link_count: 1,
            },
        ]);
        assert_eq!(
            Initramfs::open(&duplicate),
            Err(InitramfsError::DuplicatePath)
        );

        let symlink = fixture(&[FixtureEntry {
            name: "etc/link",
            mode: 0o120777,
            data: b"target",
            link_count: 1,
        }]);
        assert_eq!(
            Initramfs::open(&symlink),
            Err(InitramfsError::UnsupportedFileType)
        );
    }

    #[test]
    fn rejects_missing_trailer_and_nonzero_trailing_bytes() {
        let mut archive = Vec::new();
        append_record(
            &mut archive,
            FixtureEntry {
                name: "etc/file",
                mode: TYPE_FILE | 0o644,
                data: b"data",
                link_count: 1,
            },
        );
        assert_eq!(
            Initramfs::open(&archive),
            Err(InitramfsError::MissingTrailer)
        );

        let mut archive = fixture(&[]);
        archive.push(1);
        assert_eq!(Initramfs::open(&archive), Err(InitramfsError::TrailingData));
    }
}
