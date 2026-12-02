use crate::media::MediaSource;
use crate::{Connection, Result, StorageError, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use turso_core::LimboError;

const CHUNK: i64 = 1024 * 1024;
// PostgreSQL's standard 8 KiB build uses 2 KiB LO pages with a signed 32-bit page number.
const MAX_LENGTH: i64 = (1_i64 << 31) * 2048;
const MAX_SQL_BLOB: i64 = 1_000_000_000;
const INV_READ: i64 = 0x40000;
const INV_WRITE: i64 = 0x20000;

#[derive(Default)]
pub(crate) struct Objects {
    descriptors: HashMap<i64, Descriptor>,
    next_fd: i64,
    retired_payloads: Vec<i64>,
    pub(crate) aborted: bool,
    pub(crate) export_destination: Option<PathBuf>,
    source: Option<Arc<MediaSource>>,
    read_only: bool,
}

struct Snapshot {
    length: i64,
    base: Option<(u64, i64)>,
    payloads: BTreeMap<i64, i64>,
}

struct Descriptor {
    oid: i64,
    position: i64,
    snapshot: Option<Snapshot>,
}

fn integer(value: i64) -> Value {
    Value::from_i64(value)
}

fn query(
    conn: &Arc<Connection>,
    sql: &str,
    args: impl IntoIterator<Item = Value>,
) -> Result<Vec<Vec<Value>>> {
    // These helpers execute inside the calling LO scalar's VDBE program.
    // The nested origin keeps its writer and MVCC transaction on the outer statement.
    let mut stmt = conn.prepare_internal(sql)?;
    for (index, arg) in (NonZeroUsize::MIN.get()..).zip(args) {
        stmt.bind_at(
            NonZeroUsize::new(index).ok_or(StorageError::InvalidArgument)?,
            arg,
        )?;
    }
    Ok(stmt.run_collect_rows()?)
}

fn first_int(rows: &[Vec<Value>]) -> Result<Option<i64>> {
    rows.first()
        .map(|r| {
            r.first()
                .and_then(Value::as_int)
                .ok_or(StorageError::InvalidFormat)
        })
        .transpose()
}

fn length(conn: &Arc<Connection>, oid: i64) -> Result<i64> {
    first_int(&query(
        conn,
        "SELECT byte_length FROM pg_largeobject_metadata WHERE oid=?1",
        [integer(oid)],
    )?)?
    .filter(|n| (0..=MAX_LENGTH).contains(n))
    .ok_or(StorageError::MissingObject)
}

fn base_extent(conn: &Arc<Connection>, oid: i64) -> Result<Option<(u64, i64)>> {
    let rows = query(
        conn,
        "SELECT base_offset,base_length FROM pg_largeobject_metadata WHERE oid=?1",
        [integer(oid)],
    )?;
    match rows.first().map(Vec::as_slice) {
        Some([Value::Null, n]) if n.as_int() == Some(0) => Ok(None),
        Some([offset, n]) => {
            let start = offset
                .as_int()
                .and_then(|v| u64::try_from(v).ok())
                .ok_or(StorageError::InvalidFormat)?;
            let len = n
                .as_int()
                .filter(|n| (0..=MAX_LENGTH).contains(n))
                .ok_or(StorageError::InvalidFormat)?;
            Ok(Some((start, len)))
        }
        None => Err(StorageError::MissingObject),
        _ => Err(StorageError::InvalidFormat),
    }
}

pub(crate) fn contiguous_extent(conn: &Arc<Connection>, oid: u32) -> Result<Option<(u64, u64)>> {
    let oid = i64::from(oid);
    let Some((offset, base_len)) = base_extent(conn, oid)? else {
        return Ok(None);
    };
    let size = length(conn, oid)?;
    let modified = !query(
        conn,
        "SELECT 1 FROM heron_lo_chunks WHERE oid=?1 LIMIT 1",
        [integer(oid)],
    )?
    .is_empty();
    Ok((!modified && size <= base_len).then_some((offset, size as u64)))
}

fn copy_base(
    source: Option<&MediaSource>,
    base: Option<(u64, i64)>,
    pos: i64,
    out: &mut [u8],
) -> Result<()> {
    if let Some((offset, size)) = base
        && pos < size
    {
        let take = (size - pos).min(out.len() as i64) as usize;
        let at = offset
            .checked_add(pos as u64)
            .ok_or(StorageError::InvalidFormat)?;
        source
            .ok_or(StorageError::InvalidFormat)?
            .read(at, &mut out[..take])?;
    }
    Ok(())
}

fn payload_id(conn: &Arc<Connection>, oid: i64, chunk_no: i64) -> Result<Option<i64>> {
    first_int(&query(
        conn,
        "SELECT payload_id FROM heron_lo_chunks WHERE oid=?1 AND chunk_no=?2",
        [integer(oid), integer(chunk_no)],
    )?)
}

fn payload(conn: &Arc<Connection>, id: Option<i64>) -> Result<Vec<u8>> {
    let Some(id) = id else { return Ok(Vec::new()) };
    let rows = query(
        conn,
        "SELECT bytes FROM heron_lo_data WHERE id=?1",
        [integer(id)],
    )?;
    rows.first()
        .and_then(|r| r.first())
        .and_then(Value::to_blob)
        .filter(|b| b.len() <= CHUNK as usize)
        .map(<[u8]>::to_vec)
        .ok_or(StorageError::InvalidFormat)
}

fn set_length(conn: &Arc<Connection>, oid: i64, size: i64) -> Result<()> {
    query(
        conn,
        "UPDATE pg_largeobject_metadata SET byte_length=?2 WHERE oid=?1",
        [integer(oid), integer(size)],
    )?;
    Ok(())
}

impl Objects {
    pub(crate) fn new(source: Option<Arc<MediaSource>>, read_only: bool) -> Self {
        Self {
            source,
            read_only,
            ..Self::default()
        }
    }

    pub(crate) fn create_extent(
        &self,
        conn: &Arc<Connection>,
        offset: u64,
        length: u64,
    ) -> Result<u32> {
        if self.aborted || self.read_only || length > MAX_LENGTH as u64 {
            return Err(StorageError::InvalidArgument);
        }
        let start = i64::try_from(offset).map_err(|_| StorageError::InvalidArgument)?;
        self.source
            .as_ref()
            .ok_or(StorageError::InvalidArgument)?
            .check(offset, length)?;
        let oid = self.create(conn, 0)?;
        query(
            conn,
            "UPDATE pg_largeobject_metadata SET base_offset=?2,base_length=?3,byte_length=?3 WHERE oid=?1",
            [integer(oid), integer(start), integer(length as i64)],
        )?;
        Ok(oid as u32)
    }
    pub(crate) fn finish(&mut self, conn: &Arc<Connection>) -> Result<()> {
        if self.aborted || conn.get_auto_commit() {
            return Err(StorageError::Aborted);
        }
        for id in self.retired_payloads.drain(..) {
            query(conn, "DELETE FROM heron_lo_data WHERE id=?1", [integer(id)])?;
        }
        Ok(())
    }

    pub(crate) fn create(&self, conn: &Arc<Connection>, mut oid: i64) -> Result<i64> {
        if oid == 0 {
            loop {
                oid = first_int(&query(conn, "SELECT (random() & 4294967295)", [])?)?
                    .ok_or(StorageError::InvalidFormat)?;
                if oid > 0
                    && first_int(&query(
                        conn,
                        "SELECT oid FROM pg_largeobject_metadata WHERE oid=?1",
                        [integer(oid)],
                    )?)?
                    .is_none()
                {
                    break;
                }
            }
        }
        if u32::try_from(oid).is_err() {
            return Err(StorageError::InvalidArgument);
        }
        query(
            conn,
            "INSERT INTO pg_largeobject_metadata(oid,byte_length) VALUES(?1,0)",
            [integer(oid)],
        )?;
        Ok(oid)
    }

    pub(crate) fn open(&mut self, conn: &Arc<Connection>, oid: i64, mode: i64) -> Result<i64> {
        if mode == 0
            || mode & !(INV_READ | INV_WRITE) != 0
            || self.read_only && mode & INV_WRITE != 0
        {
            return Err(StorageError::InvalidArgument);
        }
        let size = length(conn, oid)?;
        let snapshot = if mode & INV_WRITE == 0 {
            let rows = query(
                conn,
                "SELECT chunk_no,payload_id FROM heron_lo_chunks WHERE oid=?1",
                [integer(oid)],
            )?;
            let payloads = rows
                .iter()
                .map(|r| match r.as_slice() {
                    [n, id] => Ok((
                        n.as_int().ok_or(StorageError::InvalidFormat)?,
                        id.as_int().ok_or(StorageError::InvalidFormat)?,
                    )),
                    _ => Err(StorageError::InvalidFormat),
                })
                .collect::<Result<_>>()?;
            Some(Snapshot {
                length: size,
                base: base_extent(conn, oid)?,
                payloads,
            })
        } else {
            None
        };
        let fd = self.next_fd;
        self.next_fd = fd.checked_add(1).ok_or(StorageError::InvalidArgument)?;
        self.descriptors.insert(
            fd,
            Descriptor {
                oid,
                position: 0,
                snapshot,
            },
        );
        Ok(fd)
    }

    fn descriptor(&self, fd: i64) -> Result<&Descriptor> {
        self.descriptors
            .get(&fd)
            .ok_or(StorageError::InvalidArgument)
    }

    pub(crate) fn close(&mut self, fd: i64) -> Result<i64> {
        self.descriptors
            .remove(&fd)
            .map(|_| 0)
            .ok_or(StorageError::InvalidArgument)
    }

    pub(crate) fn tell(&self, fd: i64) -> Result<i64> {
        Ok(self.descriptor(fd)?.position)
    }

    pub(crate) fn seek(
        &mut self,
        conn: &Arc<Connection>,
        fd: i64,
        offset: i64,
        whence: i64,
    ) -> Result<i64> {
        let descriptor = self
            .descriptors
            .get_mut(&fd)
            .ok_or(StorageError::InvalidArgument)?;
        let base = match whence {
            0 => 0,
            1 => descriptor.position,
            2 => match &descriptor.snapshot {
                Some(snapshot) => snapshot.length,
                None => length(conn, descriptor.oid)?,
            },
            _ => return Err(StorageError::InvalidArgument),
        };
        let pos = base
            .checked_add(offset)
            .filter(|v| (0..=MAX_LENGTH).contains(v))
            .ok_or(StorageError::InvalidArgument)?;
        descriptor.position = pos;
        Ok(pos)
    }

    pub(crate) fn read(&mut self, conn: &Arc<Connection>, fd: i64, count: i64) -> Result<Vec<u8>> {
        if !(0..=MAX_SQL_BLOB).contains(&count) {
            return Err(StorageError::InvalidArgument);
        }
        let descriptor = self
            .descriptors
            .get_mut(&fd)
            .ok_or(StorageError::InvalidArgument)?;
        let (size, base) = match &descriptor.snapshot {
            Some(snapshot) => (snapshot.length, snapshot.base),
            None => (
                length(conn, descriptor.oid)?,
                base_extent(conn, descriptor.oid)?,
            ),
        };
        let bytes = (size - descriptor.position).clamp(0, count) as usize;
        let mut out = Vec::new();
        out.try_reserve_exact(bytes).map_err(LimboError::from)?;
        out.resize(bytes, 0);
        let mut written = 0;
        while written < out.len() {
            let pos = descriptor.position + written as i64;
            let n = pos / CHUNK;
            let start = (pos % CHUNK) as usize;
            let take = (CHUNK as usize - start).min(out.len() - written);
            let id = match &descriptor.snapshot {
                Some(s) => s.payloads.get(&n).copied(),
                None => payload_id(conn, descriptor.oid, n)?,
            };
            if id.is_none() {
                copy_base(
                    self.source.as_deref(),
                    base,
                    pos,
                    &mut out[written..written + take],
                )?;
            } else {
                let chunk = payload(conn, id)?;
                let present = take.min(chunk.len().saturating_sub(start));
                if present > 0 {
                    out[written..written + present].copy_from_slice(&chunk[start..start + present]);
                }
            }
            written += take;
        }
        descriptor.position += written as i64;
        Ok(out)
    }

    fn replace(
        &mut self,
        conn: &Arc<Connection>,
        oid: i64,
        n: i64,
        old: Option<i64>,
        bytes: &[u8],
    ) -> Result<()> {
        let rows = query(
            conn,
            "INSERT INTO heron_lo_data(bytes) VALUES(?1) RETURNING id",
            [Value::from_slice(bytes).map_err(LimboError::from)?],
        )?;
        let id = first_int(&rows)?.ok_or(StorageError::InvalidFormat)?;
        if let Some(old) = old {
            query(
                conn,
                "UPDATE heron_lo_chunks SET payload_id=?3 WHERE oid=?1 AND chunk_no=?2",
                [integer(oid), integer(n), integer(id)],
            )?;
            self.retired_payloads.push(old);
        } else {
            query(
                conn,
                "INSERT INTO heron_lo_chunks(oid,chunk_no,payload_id) VALUES(?1,?2,?3)",
                [integer(oid), integer(n), integer(id)],
            )?;
        }
        Ok(())
    }

    pub(crate) fn write(&mut self, conn: &Arc<Connection>, fd: i64, bytes: &[u8]) -> Result<i64> {
        let desc = self.descriptor(fd)?;
        if desc.snapshot.is_some() {
            return Err(StorageError::InvalidArgument);
        }
        let (oid, start) = (desc.oid, desc.position);
        let count = i64::try_from(bytes.len()).map_err(|_| StorageError::InvalidArgument)?;
        let end = start
            .checked_add(count)
            .filter(|p| *p <= MAX_LENGTH)
            .ok_or(StorageError::InvalidArgument)?;
        if bytes.is_empty() {
            return Ok(0);
        }
        let size = length(conn, oid)?;
        let base = base_extent(conn, oid)?;
        let mut consumed = 0;
        while consumed < bytes.len() {
            let pos = start + consumed as i64;
            let n = pos / CHUNK;
            let offset = (pos % CHUNK) as usize;
            let take = (CHUNK as usize - offset).min(bytes.len() - consumed);
            let source = &bytes[consumed..consumed + take];
            let id = payload_id(conn, oid, n)?;
            if offset == 0 && (take == CHUNK as usize || (id.is_none() && base.is_none())) {
                self.replace(conn, oid, n, id, source)?;
            } else {
                let mut chunk = payload(conn, id)?;
                if id.is_none()
                    && let Some((_, size)) = base
                {
                    let pos = n * CHUNK;
                    chunk.resize((size - pos).clamp(0, CHUNK) as usize, 0);
                    copy_base(self.source.as_deref(), base, pos, &mut chunk)?;
                }
                chunk.resize(chunk.len().max(offset + take), 0);
                chunk[offset..offset + take].copy_from_slice(source);
                self.replace(conn, oid, n, id, &chunk)?;
            }
            consumed += take;
        }
        // Also writes metadata for in-place overwrites, so concurrent mutations of
        // the same OID conflict, including unlink and truncate.
        set_length(conn, oid, end.max(size))?;
        self.descriptors
            .get_mut(&fd)
            .ok_or(StorageError::InvalidArgument)?
            .position = end;
        Ok(count)
    }

    fn remove_chunks(&mut self, conn: &Arc<Connection>, oid: i64, first: i64) -> Result<()> {
        for row in query(
            conn,
            "DELETE FROM heron_lo_chunks WHERE oid=?1 AND chunk_no>=?2 RETURNING payload_id",
            [integer(oid), integer(first)],
        )? {
            self.retired_payloads.push(
                row.first()
                    .and_then(Value::as_int)
                    .ok_or(StorageError::InvalidFormat)?,
            );
        }
        Ok(())
    }

    pub(crate) fn truncate(&mut self, conn: &Arc<Connection>, fd: i64, size: i64) -> Result<i64> {
        let desc = self.descriptor(fd)?;
        if desc.snapshot.is_some() || !(0..=MAX_LENGTH).contains(&size) {
            return Err(StorageError::InvalidArgument);
        }
        let oid = desc.oid;
        if size < length(conn, oid)? {
            query(
                conn,
                "UPDATE pg_largeobject_metadata SET base_length=min(base_length,?2) WHERE oid=?1",
                [integer(oid), integer(size)],
            )?;
            let n = size / CHUNK;
            let tail = (size % CHUNK) as usize;
            self.remove_chunks(conn, oid, n + i64::from(tail != 0))?;
            if tail != 0
                && let Some(id) = payload_id(conn, oid, n)?
            {
                let mut bytes = payload(conn, Some(id))?;
                if bytes.len() > tail {
                    bytes.truncate(tail);
                    self.replace(conn, oid, n, Some(id), &bytes)?;
                }
            }
        }
        set_length(conn, oid, size)?;
        Ok(0)
    }

    pub(crate) fn unlink(&mut self, conn: &Arc<Connection>, oid: i64) -> Result<i64> {
        length(conn, oid)?;
        self.remove_chunks(conn, oid, 0)?;
        query(
            conn,
            "DELETE FROM pg_largeobject_metadata WHERE oid=?1",
            [integer(oid)],
        )?;
        self.descriptors.retain(|_, d| d.oid != oid);
        Ok(1)
    }

    pub(crate) fn export(
        &mut self,
        conn: &Arc<Connection>,
        oid: i64,
        filename: &str,
    ) -> Result<i64> {
        let path = Path::new(filename);
        if self.export_destination.as_deref() != Some(path) {
            return Err(StorageError::InvalidArgument);
        }
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut output = tempfile::NamedTempFile::new_in(parent)?;
        let fd = self.open(conn, oid, INV_READ)?;
        loop {
            let bytes = self.read(conn, fd, CHUNK)?;
            if bytes.is_empty() {
                break;
            }
            output.write_all(&bytes)?;
        }
        self.close(fd)?;
        output.as_file().sync_all()?;
        output.persist(path).map_err(|error| error.error)?;
        Ok(1)
    }
}
