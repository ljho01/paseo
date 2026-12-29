//! Reads a LevelDB database that another process may be writing: without its lock, without a write,
//! and only as a whole. The format is the one of LevelDB's `doc/log_format.md` and
//! `doc/table_format.md`, with Chromium's Snappy blocks.

use super::snappy;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The writer replaces files now and then. A read that such a change crosses starts over.
const ATTEMPTS: usize = 20;
const PAUSE: Duration = Duration::from_millis(50);

const LOG_BLOCK: usize = 32 * 1024;
const LOG_HEADER: usize = 7;
const TABLE_FOOTER: usize = 48;
const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;
const BLOCK_TRAILER: usize = 5;

type Bytes = Vec<u8>;

#[derive(Debug, PartialEq)]
pub enum Error {
    /// The writer changed the files meanwhile.
    Changed,
    Damaged(String),
}

fn damaged<T>(what: impl Into<String>) -> Result<T, Error> {
    Err(Error::Damaged(what.into()))
}

/// The keys that are `wanted`, with their newest values.
pub fn read(
    folder: &Path,
    wanted: impl Fn(&[u8]) -> bool,
) -> Result<HashMap<Bytes, Bytes>, String> {
    let files = Files::load(folder)?;
    let mut entries = Entries {
        wanted: &wanted,
        newest: HashMap::new(),
    };
    files
        .replay(&mut entries)
        .map_err(|error| format!("{}: {error:?}", folder.display()))?;
    Ok(entries.into_values())
}

/// The files that were the database at one moment.
struct Files {
    tables: Vec<Bytes>,
    /// Oldest first.
    logs: Vec<Bytes>,
}

impl Files {
    fn load(folder: &Path) -> Result<Self, String> {
        for _ in 0..ATTEMPTS {
            match Self::load_once(folder) {
                Ok(files) => return Ok(files),
                Err(Error::Changed) => std::thread::sleep(PAUSE),
                Err(Error::Damaged(what)) => return Err(what),
            }
        }
        Err("the database lacked a file or changed during every attempt to read it".into())
    }

    fn load_once(folder: &Path) -> Result<Self, Error> {
        let before = Manifest::read(folder)?;
        let tables = before.version.tables.iter();
        let logs = logs(folder, &before.version)?;
        let files = Self {
            tables: tables
                .map(|table| file(&table_path(folder, *table)))
                .collect::<Result<_, _>>()?,
            logs: logs
                .iter()
                .map(|log| file(&folder.join(format!("{log:06}.log"))))
                .collect::<Result<_, _>>()?,
        };
        // A log or table goes away only after the manifest says so.
        if Manifest::read(folder)?.bytes != before.bytes {
            return Err(Error::Changed);
        }
        Ok(files)
    }

    fn replay(&self, entries: &mut Entries) -> Result<(), Error> {
        for table in &self.tables {
            read_table(table, entries)?;
        }
        for log in &self.logs {
            for record in LogRecords::new(log) {
                read_batch(&record, entries)?;
            }
        }
        Ok(())
    }
}

/// A file that went away was replaced by the writer.
fn file(path: &Path) -> Result<Bytes, Error> {
    match super::read_file(path) {
        Ok(Some(bytes)) => Ok(bytes),
        Ok(None) => Err(Error::Changed),
        Err(error) => damaged(format!("{}: {error}", path.display())),
    }
}

fn table_path(folder: &Path, number: u64) -> PathBuf {
    let current = folder.join(format!("{number:06}.ldb"));
    let old = folder.join(format!("{number:06}.sst"));
    if !current.exists() && old.exists() {
        return old;
    }
    current
}

/// The logs whose writes are in no table yet, oldest first.
fn logs(folder: &Path, version: &Version) -> Result<Vec<u64>, Error> {
    let entries = std::fs::read_dir(folder)
        .or_else(|error| damaged(format!("{}: {error}", folder.display())))?;
    let oldest = version.log.unwrap_or_default();
    let mut logs: Vec<u64> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()?.strip_suffix(".log")?.parse().ok()
        })
        .filter(|log| *log >= oldest || *log == version.previous_log)
        .collect();
    if oldest > 0 && !logs.contains(&oldest) {
        return Err(Error::Changed);
    }
    logs.sort_unstable();
    Ok(logs)
}

struct Entries<'a> {
    wanted: &'a dyn Fn(&[u8]) -> bool,
    /// The number of the write, and the value unless it deleted the key.
    newest: HashMap<Bytes, (u64, Option<Bytes>)>,
}

impl Entries<'_> {
    /// `sequence` grows with every write, so the order in which files are read does not matter.
    fn add(&mut self, key: &[u8], sequence: u64, value: Option<&[u8]>) {
        let newer = self
            .newest
            .get(key)
            .is_none_or(|(known, _)| *known <= sequence);
        if newer && (self.wanted)(key) {
            let value = value.map(<[u8]>::to_vec);
            self.newest.insert(key.to_vec(), (sequence, value));
        }
    }

    fn into_values(self) -> HashMap<Bytes, Bytes> {
        self.newest
            .into_iter()
            .filter_map(|(key, (_, value))| Some((key, value?)))
            .collect()
    }
}

/// Which files belong to the database.
#[derive(Default)]
struct Version {
    tables: HashSet<u64>,
    /// The oldest log that is needed. A database that never had a table names none, with a zero.
    log: Option<u64>,
    previous_log: u64,
}

struct Manifest {
    bytes: Bytes,
    version: Version,
}

impl Manifest {
    fn read(folder: &Path) -> Result<Self, Error> {
        let current = match super::read_file(&folder.join("CURRENT")) {
            Ok(Some(current)) => current,
            Ok(None) => return damaged(format!("{} holds no database", folder.display())),
            Err(error) => return damaged(format!("{}: {error}", folder.display())),
        };
        let name = String::from_utf8_lossy(&current).trim_end().to_string();
        if !name.starts_with("MANIFEST-") || name.contains('/') {
            return damaged("CURRENT names no manifest");
        }
        let bytes = file(&folder.join(name))?;
        let mut version = Version::default();
        let mut records = LogRecords::new(&bytes);
        for record in &mut records {
            version.apply(&record)?;
        }
        // Without one of its records, it would name the wrong files.
        if records.lost || version.log.is_none() {
            return damaged("the manifest is damaged");
        }
        Ok(Self { bytes, version })
    }
}

impl Version {
    fn apply(&mut self, edit: &[u8]) -> Result<(), Error> {
        let mut input = Input(edit);
        while !input.0.is_empty() {
            match input.number()? {
                // The comparator's name and the start of the next compaction.
                1 => drop(input.sized()?),
                2 => self.log = Some(input.number()?),
                3 | 4 => drop(input.number()?),
                5 => {
                    input.number()?;
                    input.sized()?;
                }
                6 => {
                    input.number()?;
                    let table = input.number()?;
                    self.tables.remove(&table);
                }
                7 => {
                    input.number()?;
                    let table = input.number()?;
                    input.number()?;
                    input.sized()?;
                    input.sized()?;
                    self.tables.insert(table);
                }
                9 => self.previous_log = input.number()?,
                tag => return damaged(format!("unknown manifest field {tag}")),
            }
        }
        Ok(())
    }
}

fn read_batch(batch: &[u8], entries: &mut Entries) -> Result<(), Error> {
    let mut input = Input(batch);
    let first = u64::from_le_bytes(input.array()?);
    let count = u32::from_le_bytes(input.array()?);
    for sequence in (first..).take(count as usize) {
        match input.array::<1>()? {
            [0] => entries.add(input.sized()?, sequence, None),
            [1] => {
                let key = input.sized()?;
                entries.add(key, sequence, Some(input.sized()?));
            }
            [kind] => return damaged(format!("unknown kind of write {kind}")),
        }
    }
    Ok(())
}

fn read_table(table: &[u8], entries: &mut Entries) -> Result<(), Error> {
    let Some(footer) = table.len().checked_sub(TABLE_FOOTER) else {
        return damaged("too short");
    };
    let mut footer = Input(&table[footer..]);
    let magic = &footer.0[TABLE_FOOTER - 8..];
    if magic != TABLE_MAGIC.to_le_bytes() {
        return damaged("no table");
    }
    let _filters = (footer.number()?, footer.number()?);
    let index = block(table, footer.number()?, footer.number()?)?;
    each_entry(&index, |_, handle| {
        let mut handle = Input(handle);
        let data = block(table, handle.number()?, handle.number()?)?;
        each_entry(&data, |key, value| {
            let Some((key, trailer)) = key.split_last_chunk::<8>() else {
                return damaged("short key");
            };
            let trailer = u64::from_le_bytes(*trailer);
            let value = (trailer & 0xff == 1).then_some(value);
            entries.add(key, trailer >> 8, value);
            Ok(())
        })
    })
}

fn block(table: &[u8], offset: u64, size: u64) -> Result<Bytes, Error> {
    let (offset, size) = (offset as usize, size as usize);
    let end = offset
        .checked_add(size)
        .and_then(|end| end.checked_add(BLOCK_TRAILER))
        .filter(|end| *end <= table.len());
    let Some(end) = end else {
        return damaged("a block outside the file");
    };
    let (checked, checksum) = table[offset..end].split_at(size + 1);
    if masked_crc(checked).to_le_bytes() != checksum {
        return damaged("a block with a wrong checksum");
    }
    let data = &checked[..size];
    match checked[size] {
        0 => Ok(data.to_vec()),
        1 => {
            snappy::decompress(data).map_or_else(|| damaged("a block that does not decompress"), Ok)
        }
        kind => damaged(format!("unknown compression {kind}")),
    }
}

/// Keys leave out what they share with the one before.
fn each_entry(
    block: &[u8],
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let Some((rest, restarts)) = block.split_last_chunk::<4>() else {
        return damaged("a block without an end");
    };
    let restarts = u32::from_le_bytes(*restarts) as usize * 4;
    let Some(end) = rest.len().checked_sub(restarts) else {
        return damaged("a block without its index");
    };
    let mut input = Input(&rest[..end]);
    let mut key = Vec::new();
    while !input.0.is_empty() {
        let shared = input.number()? as usize;
        let own = input.number()? as usize;
        let value = input.number()? as usize;
        if shared > key.len() {
            return damaged("a key without its start");
        }
        key.truncate(shared);
        key.extend_from_slice(input.take(own)?);
        visit(&key, input.take(value)?)?;
    }
    Ok(())
}

/// The records of a log or manifest. The end may be missing, because the writer is not done or was
/// stopped, and a damaged block costs only its own records, as in LevelDB.
struct LogRecords<'a> {
    log: &'a [u8],
    at: usize,
    /// A damaged block was left out.
    lost: bool,
}

impl<'a> LogRecords<'a> {
    fn new(log: &'a [u8]) -> Self {
        Self {
            log,
            at: 0,
            lost: false,
        }
    }

    /// The next piece of a record and its kind, which is zero for the rest of a damaged block.
    fn piece(&mut self) -> Option<(u8, &'a [u8])> {
        loop {
            let left = LOG_BLOCK - self.at % LOG_BLOCK;
            if left < LOG_HEADER {
                self.at += left;
                continue;
            }
            let header = self.log.get(self.at..self.at + LOG_HEADER)?;
            let length = u16::from_le_bytes([header[4], header[5]]) as usize;
            let start = self.at + LOG_HEADER;
            if length > left - LOG_HEADER {
                return Some(self.skip(left));
            }
            let data = self.log.get(start..start + length)?;
            let checked = &self.log[self.at + 6..start + length];
            if header[..4] != masked_crc(checked).to_le_bytes() {
                return Some(self.skip(left));
            }
            self.at = start + length;
            return Some((header[6], data));
        }
    }

    fn skip(&mut self, left: usize) -> (u8, &'a [u8]) {
        self.lost = true;
        self.at += left;
        (0, &[])
    }
}

impl Iterator for LogRecords<'_> {
    type Item = Bytes;

    fn next(&mut self) -> Option<Bytes> {
        let mut record: Option<Bytes> = None;
        loop {
            let (kind, data) = self.piece()?;
            match (kind, &mut record) {
                (1, _) => return Some(data.to_vec()),
                (2, _) => record = Some(data.to_vec()),
                (3, Some(started)) => started.extend_from_slice(data),
                (4, Some(started)) => {
                    started.extend_from_slice(data);
                    return record;
                }
                _ => record = None,
            }
        }
    }
}

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let Some((taken, rest)) = self.0.split_at_checked(length) else {
            return damaged("an entry that ends too early");
        };
        self.0 = rest;
        Ok(taken)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        Ok(self.take(N)?.try_into().expect("took as many"))
    }

    /// Seven bits in a byte, the lowest first.
    fn number(&mut self) -> Result<u64, Error> {
        let mut number = 0;
        for shift in (0..64).step_by(7) {
            let [byte] = self.array()?;
            number |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(number);
            }
        }
        damaged("a number that is too long")
    }

    fn sized(&mut self) -> Result<&'a [u8], Error> {
        let length = self.number()?;
        self.take(length as usize)
    }
}

/// CRC-32C, changed as LevelDB stores it.
fn masked_crc(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut index = 0;
        while index < 256 {
            let mut value = index as u32;
            let mut bit = 0;
            while bit < 8 {
                value = (value >> 1) ^ (0x82f6_3b78 & (value & 1).wrapping_neg());
                bit += 1;
            }
            table[index] = value;
            index += 1;
        }
        table
    };
    let crc = !bytes.iter().fold(u32::MAX, |crc, byte| {
        (crc >> 8) ^ TABLE[((crc ^ u32::from(*byte)) & 0xff) as usize]
    });
    crc.rotate_right(15).wrapping_add(0xa282_ead8)
}

/// Databases as LevelDB writes them, for tests.
#[cfg(test)]
pub mod testing {
    use super::*;

    pub const DELETED: Option<&[u8]> = None;

    fn number(mut value: usize) -> Bytes {
        let mut bytes = Vec::new();
        while value > 0x7f {
            bytes.push(value as u8 | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
        bytes
    }

    fn sized(bytes: &[u8]) -> Bytes {
        [&number(bytes.len())[..], bytes].concat()
    }

    /// A log with `records`, cut into blocks.
    pub fn log(records: &[Bytes]) -> Bytes {
        let mut log = Vec::new();
        for record in records {
            let mut left = &record[..];
            let mut first = true;
            loop {
                let room = LOG_BLOCK - log.len() % LOG_BLOCK;
                if room < LOG_HEADER {
                    log.resize(log.len() + room, 0);
                    continue;
                }
                let (piece, rest) = left.split_at(left.len().min(room - LOG_HEADER));
                let kind = match (first, rest.is_empty()) {
                    (true, true) => 1,
                    (true, false) => 2,
                    (false, false) => 3,
                    (false, true) => 4,
                };
                let checked = [&[kind], piece].concat();
                log.extend(masked_crc(&checked).to_le_bytes());
                log.extend((piece.len() as u16).to_le_bytes());
                log.extend(checked);
                (left, first) = (rest, false);
                if left.is_empty() {
                    break;
                }
            }
        }
        log
    }

    pub fn batch(first: u64, writes: &[(&[u8], Option<&[u8]>)]) -> Bytes {
        let mut batch = first.to_le_bytes().to_vec();
        batch.extend((writes.len() as u32).to_le_bytes());
        for (key, value) in writes {
            batch.push(value.is_some().into());
            batch.extend(sized(key));
            batch.extend(value.map(sized).unwrap_or_default());
        }
        batch
    }

    /// A table with one block, whose entries have to come in the order of their keys.
    pub fn table(entries: &[(&[u8], u64, Option<&[u8]>)], compressed: bool) -> Bytes {
        let block = |entries: &[(Bytes, Bytes)]| {
            let mut block = Vec::new();
            let mut last: &[u8] = &[];
            for (key, value) in entries {
                let shared = last.iter().zip(key).take_while(|(a, b)| a == b).count();
                block.extend(number(shared));
                block.extend(number(key.len() - shared));
                block.extend(number(value.len()));
                block.extend(&key[shared..]);
                block.extend(value);
                last = key;
            }
            // One restart, at the start.
            block.extend([0, 0, 0, 0, 1, 0, 0, 0]);
            block
        };
        let mut table = Vec::new();
        let mut add = |block: &[u8], compressed: bool| {
            let mut data = block.to_vec();
            if compressed {
                // One literal with a length of two bytes.
                data = [
                    &number(block.len())[..],
                    &[61 << 2],
                    &(block.len() as u16 - 1).to_le_bytes(),
                    block,
                ]
                .concat();
            }
            let handle = [number(table.len()), number(data.len())].concat();
            data.push(compressed.into());
            let checksum = masked_crc(&data);
            table.extend(data);
            table.extend(checksum.to_le_bytes());
            handle
        };
        let internal = |key: &[u8], sequence: u64, kind: bool| {
            [key, &(sequence << 8 | u64::from(kind)).to_le_bytes()].concat()
        };
        let data: Vec<_> = entries
            .iter()
            .map(|(key, sequence, value)| {
                let value = value.map(<[u8]>::to_vec);
                (
                    internal(key, *sequence, value.is_some()),
                    value.unwrap_or_default(),
                )
            })
            .collect();
        let handle = add(&block(&data), compressed);
        let index = add(&block(&[(b"\xff".to_vec(), handle)]), false);
        let mut footer = [vec![0, 0], index].concat();
        footer.resize(TABLE_FOOTER - 8, 0);
        table.extend(footer);
        table.extend(TABLE_MAGIC.to_le_bytes());
        table
    }

    /// Makes `log` and `tables` the files of the database in `folder`.
    pub fn manifest(folder: &Path, log_number: usize, tables: &[usize], removed: &[usize]) {
        let mut edits = vec![[vec![1], sized(b"leveldb.BytewiseComparator")].concat()];
        for table in tables.iter().chain(removed) {
            let bounds = [sized(b"a\0\0\0\0\0\0\0\0"), sized(b"z\0\0\0\0\0\0\0\0")].concat();
            edits.push([vec![7, 0], number(*table), vec![100], bounds].concat());
        }
        let gone = removed
            .iter()
            .flat_map(|table| [vec![6, 0], number(*table)].concat());
        edits.push(gone.collect());
        edits.push([vec![2], number(log_number), vec![9, 0, 3, 50, 4, 99]].concat());
        std::fs::write(folder.join("MANIFEST-000001"), log(&edits)).unwrap();
        std::fs::write(folder.join("CURRENT"), "MANIFEST-000001\n").unwrap();
    }

    /// A database that has only a log, as one that was never large has.
    pub fn database(folder: &Path, entries: &[(&[u8], &[u8])]) {
        std::fs::create_dir_all(folder).unwrap();
        let writes: Vec<_> = entries
            .iter()
            .map(|(key, value)| (*key, Some(*value)))
            .collect();
        std::fs::write(folder.join("000003.log"), log(&[batch(1, &writes)])).unwrap();
        manifest(folder, 3, &[], &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn all(folder: &Path) -> Result<Vec<(String, String)>, String> {
        let text = |bytes: &Bytes| String::from_utf8_lossy(bytes).into_owned();
        let entries = read(folder, |_| true)?;
        let mut entries: Vec<_> = entries.iter().map(|(k, v)| (text(k), text(v))).collect();
        entries.sort();
        Ok(entries)
    }

    fn pairs(expected: &[(&str, &str)]) -> Result<Vec<(String, String)>, String> {
        Ok(expected
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect())
    }

    #[test]
    fn the_checksum_is_the_one_of_leveldb() {
        // From the tests of LevelDB, before the masking.
        let unmasked = |bytes: &[u8]| masked_crc(bytes).wrapping_sub(0xa282_ead8).rotate_left(15);
        assert_eq!(unmasked(&[0; 32]), 0x8a91_36aa);
        assert_eq!(unmasked(&[0xff; 32]), 0x62a8_ab43);
    }

    #[test]
    fn the_newest_write_wins_over_logs_and_tables() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let file = |name: &str, bytes: Bytes| std::fs::write(folder.join(name), bytes).unwrap();
        file(
            "000004.ldb",
            table(&[(b"a", 1, Some(b"old")), (b"ab", 2, Some(b"kept"))], false),
        );
        file(
            "000005.sst",
            table(&[(b"a", 5, Some(b"newer")), (b"b", 6, Some(b"gone"))], true),
        );
        file(
            "000006.ldb",
            table(&[(b"stale", 7, Some(b"compacted away"))], false),
        );
        file(
            "000002.log",
            log(&[batch(1, &[(b"stale", Some(b"in a table"))])]),
        );
        file(
            "000008.log",
            log(&[batch(10, &[(b"b", DELETED), (b"c", Some(b"1"))])]),
        );
        file("000009.log", log(&[batch(12, &[(b"c", Some(b"2"))])]));
        manifest(folder, 8, &[4, 5], &[6]);
        assert_eq!(
            all(folder),
            pairs(&[("a", "newer"), ("ab", "kept"), ("c", "2")])
        );
        let some = read(folder, |key| key == b"c").unwrap();
        assert_eq!(some, HashMap::from([(b"c".to_vec(), b"2".to_vec())]));
    }

    #[test]
    fn a_record_spans_blocks_and_an_unfinished_one_is_left_out() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let long = vec![b'x'; 3 * LOG_BLOCK];
        let records = [
            batch(1, &[(b"long", Some(&long))]),
            batch(2, &[(b"short", Some(b"y"))]),
            batch(3, &[(b"last", Some(&long))]),
        ];
        let whole = log(&records);
        std::fs::write(folder.join("000003.log"), &whole).unwrap();
        manifest(folder, 3, &[], &[]);
        assert_eq!(all(folder).unwrap().len(), 3);
        for cut in [1, LOG_BLOCK, 2 * LOG_BLOCK] {
            std::fs::write(folder.join("000003.log"), &whole[..whole.len() - cut]).unwrap();
            let keys: Vec<String> = all(folder)
                .unwrap()
                .into_iter()
                .map(|(key, _)| key)
                .collect();
            assert_eq!(keys, ["long", "short"]);
        }
    }

    #[test]
    fn a_damaged_block_costs_only_its_own_records() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let long = vec![b'x'; 3 * LOG_BLOCK];
        let mut log = log(&[
            batch(1, &[(b"before", Some(b"1"))]),
            batch(2, &[(b"across", Some(&long))]),
            batch(3, &[(b"after", Some(b"3"))]),
        ]);
        log[LOG_BLOCK + 100] ^= 1;
        std::fs::write(folder.join("000003.log"), log).unwrap();
        manifest(folder, 3, &[], &[]);
        assert_eq!(all(folder), pairs(&[("after", "3"), ("before", "1")]));
    }

    #[test]
    fn a_header_that_does_not_fit_its_block_goes_to_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let empty = batch(1, &[(b"a", Some(&[]))]).len();
        for left in 0..=LOG_HEADER {
            // The length of the value takes three bytes here instead of one.
            let filler = vec![b'x'; LOG_BLOCK - LOG_HEADER - left - empty - 2];
            let records = [
                batch(1, &[(b"a", Some(&filler))]),
                batch(2, &[(b"b", Some(b"after"))]),
            ];
            let log = log(&records);
            std::fs::write(folder.join("000003.log"), log).unwrap();
            manifest(folder, 3, &[], &[]);
            let entries = all(folder).unwrap();
            assert_eq!(entries.len(), 2, "{left} bytes left");
            assert_eq!(entries[1].1, "after");
        }
    }

    #[test]
    fn damage_is_reported_and_a_missing_table_is_tried_again() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        assert!(all(folder).unwrap_err().contains("holds no database"));

        let good = table(&[(b"a", 1, Some(b"value"))], true);
        manifest(folder, 8, &[4], &[]);
        std::fs::write(folder.join("000008.log"), "").unwrap();
        let path = folder.join("000004.ldb");
        for damage in [
            3,
            good.len() - 60,
            good.len() - TABLE_FOOTER + 2,
            good.len() - 1,
        ] {
            let mut bad = good.clone();
            bad[damage] ^= 0xff;
            std::fs::write(&path, bad).unwrap();
            assert!(all(folder).is_err(), "byte {damage}");
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(Files::load_once(folder).err(), Some(Error::Changed));

        // A manifest that lost a part would name fewer files, and nobody would miss them.
        let manifest = folder.join("MANIFEST-000001");
        let whole = std::fs::read(&manifest).unwrap();
        for (length, damage) in [(0, None), (20, None), (whole.len(), Some(10))] {
            let mut bad = whole[..length].to_vec();
            if let Some(byte) = damage {
                bad[byte] ^= 0xff;
            }
            std::fs::write(&manifest, bad).unwrap();
            assert!(all(folder).unwrap_err().contains("manifest"), "{length}");
        }
        std::fs::write(&manifest, whole).unwrap();

        let writer = std::thread::spawn({
            let unfinished = folder.join("unfinished");
            move || {
                std::thread::sleep(PAUSE);
                std::fs::write(&unfinished, good).unwrap();
                std::fs::rename(unfinished, path).unwrap();
            }
        });
        assert_eq!(all(folder), pairs(&[("a", "value")]));
        writer.join().unwrap();

        std::fs::remove_file(folder.join("000008.log")).unwrap();
        assert_eq!(Files::load_once(folder).err(), Some(Error::Changed));
    }
}
