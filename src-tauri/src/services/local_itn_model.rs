use std::{io, path::Path};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn check_model(size: u64, hash: Sha256, expected_size: u64, sha256: &str) -> io::Result<()> {
    if size != expected_size || format!("{:x}", hash.finalize()) != sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ITN model checksum mismatch",
        ));
    }
    Ok(())
}

pub(super) async fn verify_model(path: &Path, size: u64, sha256: &str) -> io::Result<()> {
    let mut file = tokio::fs::File::open(path).await?;
    if file.metadata().await?.len() != size {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ITN model size mismatch",
        ));
    }
    let mut buffer = vec![0; 256 * 1024];
    let mut hash = Sha256::new();
    let mut read = 0;
    loop {
        let count = file.read(&mut buffer).await?;
        if count == 0 {
            break;
        }
        read += count as u64;
        hash.update(&buffer[..count]);
    }
    check_model(read, hash, size, sha256)
}

pub(super) async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    size: u64,
    sha256: &str,
) -> io::Result<()> {
    let mut response = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| io::Error::other(error.without_url()))?;
    let directory = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    tokio::fs::create_dir_all(directory).await?;
    let (file, staging) = tempfile::NamedTempFile::new_in(directory)?.into_parts();
    let mut file = tokio::fs::File::from_std(file);
    let mut hash = Sha256::new();
    let mut received = 0;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| io::Error::other(error.without_url()))?
    {
        if chunk.len() as u64 > size - received {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ITN download is too large",
            ));
        }
        file.write_all(&chunk).await?;
        received += chunk.len() as u64;
        hash.update(&chunk);
    }
    file.flush().await?;
    check_model(received, hash, size, sha256)?;
    drop(file);
    staging.persist(path).map_err(|error| error.error)
}
