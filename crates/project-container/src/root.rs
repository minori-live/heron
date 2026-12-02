use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

use sha2::{Digest, Sha256};

use crate::{ContainerError, Extent, copy_verified};

const SLOT_SIZE: u64 = 4096;
pub(super) const DATA_START: u64 = 2 * SLOT_SIZE;
const MAGIC: &[u8; 8] = b"HRSTUDIO";
const VERSION: u32 = 1;
const HEADER: usize = 72;
const RECORD: usize = HEADER + 32;

#[derive(Clone, Copy)]
pub(super) struct Root {
    pub generation: u64,
    pub snapshot: Extent,
}

impl Root {
    pub fn write(self, file: &mut File) -> io::Result<()> {
        let mut bytes = [0; RECORD];
        bytes[..8].copy_from_slice(MAGIC);
        bytes[8..12].copy_from_slice(&VERSION.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.generation.to_le_bytes());
        bytes[24..32].copy_from_slice(&self.snapshot.offset.to_le_bytes());
        bytes[32..40].copy_from_slice(&self.snapshot.length.to_le_bytes());
        bytes[40..HEADER].copy_from_slice(&self.snapshot.digest);
        let checksum = Sha256::digest(&bytes[..HEADER]);
        bytes[HEADER..].copy_from_slice(&checksum);
        file.seek(SeekFrom::Start(((self.generation - 1) % 2) * SLOT_SIZE))?;
        file.write_all(&bytes)
    }

    pub fn load(file: &mut File) -> Result<Self, ContainerError> {
        let length = file.metadata()?.len();
        if length < DATA_START {
            return Err(ContainerError::InvalidRoot);
        }
        let mut roots = Vec::with_capacity(2);
        for slot in 0..2 {
            file.seek(SeekFrom::Start(slot * SLOT_SIZE))?;
            let mut bytes = [0; RECORD];
            file.read_exact(&mut bytes)?;
            if &bytes[..8] != MAGIC || bytes[HEADER..] != Sha256::digest(&bytes[..HEADER])[..] {
                continue;
            }
            let version = u32::from_le_bytes(bytes[8..12].try_into().expect("four-byte field"));
            let generation = number(&bytes[16..24]);
            if generation == 0 || (generation - 1) % 2 != slot {
                continue;
            }
            let snapshot = Extent {
                offset: number(&bytes[24..32]),
                length: number(&bytes[32..40]),
                digest: bytes[40..HEADER].try_into().expect("SHA-256 field"),
            };
            roots.push((generation, version, snapshot));
        }
        roots.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
        for (generation, version, snapshot) in roots {
            if version != VERSION {
                return Err(ContainerError::UnsupportedVersion(version));
            }
            if snapshot.length == 0 || snapshot.check(length).is_err() {
                continue;
            }
            match copy_verified(file, snapshot, io::sink()) {
                Ok(()) => {
                    return Ok(Self {
                        generation,
                        snapshot,
                    });
                }
                Err(ContainerError::Checksum) => continue,
                Err(error) => return Err(error),
            }
        }
        Err(ContainerError::InvalidRoot)
    }
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("eight-byte field"))
}
