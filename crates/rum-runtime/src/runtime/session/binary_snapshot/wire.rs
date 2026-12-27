//! V1 framing. Section lengths exclude their two u32 fields. The header
//! length includes the entire image, including the header itself.

use super::{Deadline, Phase, Result};

const MAGIC: &[u8; 8] = b"\xffRUMSNAP";
const TOTAL_OFFSET: usize = 12;
const MAX_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MAX_ROWS: usize = 65_536;
const MAX_TEXT: usize = 64 * 1024;
pub(super) const MAX_INTEGER: usize = 4096;

pub(super) struct Writer<'a, const VERSION: u16> {
    deadline: &'a Deadline<VERSION>,
    bytes: Vec<u8>,
    rows: usize,
}

impl<'a, const VERSION: u16> Writer<'a, VERSION> {
    pub(super) fn new(deadline: &'a Deadline<VERSION>) -> Result<Self> {
        let mut out = Self {
            deadline,
            bytes: Vec::new(),
            rows: 0,
        };
        out.put(MAGIC)?;
        out.put(&VERSION.to_le_bytes())?;
        out.put(&0u16.to_le_bytes())?;
        out.index(0)?;
        Ok(out)
    }

    pub(super) fn section(
        &mut self,
        count: usize,
        write: impl FnOnce(&mut Self) -> Result<()>,
    ) -> Result<()> {
        self.rows = add_rows(self.rows, count)?;
        let offset = self.bytes.len();
        self.index(0)?;
        self.index(count)?;
        let start = self.bytes.len();
        write(self)?;
        self.patch_size(offset, self.bytes.len() - start)
    }

    pub(super) fn finish(mut self) -> Result<Vec<u8>> {
        self.patch_size(TOTAL_OFFSET, self.bytes.len())?;
        Ok(self.bytes)
    }

    fn patch_size(&mut self, offset: usize, size: usize) -> Result<()> {
        let len = u32::try_from(size).map_err(|_| "size overflow")?;
        self.bytes[offset..offset + 4].copy_from_slice(&len.to_le_bytes());
        Ok(())
    }

    fn put(&mut self, bytes: &[u8]) -> Result<()> {
        self.deadline.poll(Phase::Write)?;
        if bytes.len() > MAX_BYTES - self.bytes.len() {
            return Err("image too large");
        }
        self.bytes
            .try_reserve(bytes.len())
            .map_err(|_| "image allocation failed")?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }

    pub(super) fn byte(&mut self, value: u8) -> Result<()> {
        self.put(&[value])
    }

    pub(super) fn index(&mut self, value: usize) -> Result<()> {
        self.put(
            &u32::try_from(value)
                .map_err(|_| "index overflow")?
                .to_le_bytes(),
        )
    }

    pub(super) fn mask(&mut self, value: u16) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    pub(super) fn counter(&mut self, value: u64) -> Result<()> {
        self.put(&value.to_le_bytes())
    }

    pub(super) fn text(&mut self, value: &str) -> Result<()> {
        if value.len() > MAX_TEXT {
            return Err("string too long");
        }
        self.index(value.len())?;
        self.put(value.as_bytes())
    }

    pub(super) fn magnitude(&mut self, value: &[u8]) -> Result<()> {
        if value.len() > MAX_INTEGER {
            return Err("integer too large");
        }
        self.index(value.len())?;
        self.put(value)
    }
}

#[inline]
fn add_rows(current: usize, count: usize) -> Result<usize> {
    current
        .checked_add(count)
        .filter(|&n| n <= MAX_ROWS)
        .ok_or("too many rows")
}

pub(super) struct Reader<'a, const VERSION: u16>(&'a [u8]);

impl<'a, const VERSION: u16> Reader<'a, VERSION> {
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    pub(super) fn rest(&self) -> &'a [u8] {
        self.0
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (prefix, rest) = self.0.split_at_checked(count).ok_or("truncated image")?;
        self.0 = rest;
        Ok(prefix)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| "invalid field size")
    }

    pub(super) fn byte(&mut self) -> Result<u8> {
        let [value] = self.fixed()?;
        Ok(value)
    }

    pub(super) fn boolean(&mut self) -> Result<bool> {
        match self.byte()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid boolean"),
        }
    }

    pub(super) fn index(&mut self) -> Result<usize> {
        Ok(u32::from_le_bytes(self.fixed()?) as usize)
    }

    pub(super) fn mask(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.fixed()?))
    }

    pub(super) fn counter(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.fixed()?))
    }

    pub(super) fn text(&mut self) -> Result<&'a str> {
        let len = self.index()?;
        if len > MAX_TEXT {
            return Err("string too long");
        }
        std::str::from_utf8(self.take(len)?).map_err(|_| "invalid UTF-8")
    }

    pub(super) fn magnitude(&mut self) -> Result<&'a [u8]> {
        let len = self.index()?;
        if len > MAX_INTEGER {
            return Err("integer too large");
        }
        self.take(len)
    }

    pub(super) fn finish(self) -> Result<()> {
        if self.0.is_empty() {
            Ok(())
        } else {
            Err("trailing bytes")
        }
    }
}

pub(super) struct Section<'a, const VERSION: u16> {
    pub(super) count: usize,
    pub(super) data: Reader<'a, VERSION>,
}

impl<const VERSION: u16> Section<'_, VERSION> {
    pub(super) fn require_empty(self) -> Result<()> {
        if self.count != 0 {
            return Err("unsupported snapshot section");
        }
        self.data.finish()
    }
}

pub(super) fn sections<const VERSION: u16>(bytes: &[u8]) -> Result<[Section<'_, VERSION>; 5]> {
    if bytes.len() > MAX_BYTES {
        return Err("image too large");
    }
    let mut source = Reader::<VERSION>(bytes);
    if source.take(MAGIC.len())? != MAGIC {
        return Err("wrong snapshot magic");
    }
    if u16::from_le_bytes(source.fixed()?) != VERSION {
        return Err("unknown snapshot version");
    }
    if u16::from_le_bytes(source.fixed()?) != 0 {
        return Err("unknown snapshot flags");
    }
    if source.index()? != bytes.len() {
        return Err("invalid total length");
    }
    let mut rows = 0;
    let mut section = || {
        let len = source.index()?;
        let count = source.index()?;
        rows = add_rows(rows, count)?;
        Ok(Section {
            count,
            data: Reader(source.take(len)?),
        })
    };
    let result = [section()?, section()?, section()?, section()?, section()?];
    source.finish()?;
    Ok(result)
}
