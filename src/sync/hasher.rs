use std::fs::File;
use std::io::Read;

use sha2::{Digest, Sha256};

use crate::model::EMPTY_HASH;

pub const DEFAULT_HASH_CHUNK_SIZE: usize = 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ChildRecord {
    pub name: String,
    pub is_dir: bool,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryHashResult {
    pub sha256: String,
    pub total_size: u64,
}

pub struct FileHasher {
    buffer: Vec<u8>,
}

impl FileHasher {
    pub fn new(chunk_size: usize) -> Self {
        let size = if chunk_size > 0 {
            chunk_size
        } else {
            DEFAULT_HASH_CHUNK_SIZE
        };
        Self {
            buffer: vec![0u8; size],
        }
    }

    pub fn hash_file<F>(
        &mut self,
        file_path: &str,
        file_size: u64,
        on_chunk: Option<&mut F>,
    ) -> std::io::Result<String>
    where
        F: FnMut(u64, u64),
    {
        if file_size == 0 {
            return Ok(EMPTY_HASH.to_string());
        }
        if self.buffer.is_empty() {
            self.buffer.resize(DEFAULT_HASH_CHUNK_SIZE, 0);
        }
        hash_file_with_buffer(file_path, file_size, &mut self.buffer, on_chunk)
    }
}

pub fn hash_file(file_path: &str, file_size: u64) -> std::io::Result<String> {
    if file_size == 0 {
        return Ok(EMPTY_HASH.to_string());
    }
    let buf_size = (file_size as usize).min(DEFAULT_HASH_CHUNK_SIZE);
    let mut buf = vec![0u8; buf_size];
    hash_file_with_buffer::<fn(u64, u64)>(file_path, file_size, &mut buf, None)
}

/// Computes the deterministic SHA-256 Merkle hash and total byte size of a
/// directory, sorting `children` in-place by UTF-8 byte order.
pub fn hash_directory(children: &mut [ChildRecord]) -> DirectoryHashResult {
    if children.is_empty() {
        return DirectoryHashResult {
            sha256: EMPTY_HASH.to_string(),
            total_size: 0,
        };
    }

    children.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));

    let mut total_size = 0u64;
    let mut hasher = Sha256::new();
    for child in children.iter() {
        total_size = total_size.saturating_add(child.size);
        hasher.update(if child.is_dir { b"D:" } else { b"F:" });
        hasher.update(child.name.as_bytes());
        hasher.update(b":");
        hasher.update(child.sha256.as_bytes());
        hasher.update(b"\n");
    }

    DirectoryHashResult {
        sha256: to_lower_hex(&hasher.finalize()),
        total_size,
    }
}

fn hash_file_with_buffer<F>(
    file_path: &str,
    file_size: u64,
    buffer: &mut [u8],
    mut on_chunk: Option<&mut F>,
) -> std::io::Result<String>
where
    F: FnMut(u64, u64),
{
    let mut file = File::open(file_path)?;
    let mut hasher = Sha256::new();
    let mut bytes_hashed = 0u64;
    loop {
        let n = file.read(buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        bytes_hashed += n as u64;
        if let Some(cb) = on_chunk.as_mut() {
            cb(bytes_hashed, file_size);
        }
    }
    Ok(to_lower_hex(&hasher.finalize()))
}

pub fn to_lower_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_and_dir_hash_to_zero() {
        assert_eq!(hash_file("/dev/null", 0).unwrap(), EMPTY_HASH);
        let mut empty = Vec::new();
        let res = hash_directory(&mut empty);
        assert_eq!(res.sha256, EMPTY_HASH);
        assert_eq!(res.total_size, 0);
    }

    #[test]
    fn directory_hash_is_order_independent() {
        let mut c1 = vec![
            ChildRecord {
                name: "b.txt".into(),
                is_dir: false,
                sha256: "hash_b".into(),
                size: 20,
            },
            ChildRecord {
                name: "a.txt".into(),
                is_dir: false,
                sha256: "hash_a".into(),
                size: 10,
            },
            ChildRecord {
                name: "sub".into(),
                is_dir: true,
                sha256: "hash_sub".into(),
                size: 50,
            },
        ];
        let mut c2 = vec![c1[2].clone(), c1[1].clone(), c1[0].clone()];
        let r1 = hash_directory(&mut c1);
        let r2 = hash_directory(&mut c2);
        assert_eq!(r1, r2);
        assert_eq!(r1.total_size, 80);
        assert_eq!(r1.sha256.len(), 64);
    }
}
