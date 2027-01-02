//! SHA-256 checksums for files and GNU-style checksum manifests.

use saeos_crypto::Sha256;
use std::fs::{self, File};
use std::io::{self, Read};
use std::process::ExitCode;

fn report(path: &str, error: io::Error) -> u8 {
    eprintln!("sha256sum: {path}: {error}");
    1
}

fn hash(path: &str) -> io::Result<[u8; 32]> {
    let mut file = File::open(path)?;
    let mut sha = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            return Ok(sha.finish());
        }
        sha.try_update(&buffer[..count])
            .map_err(|_| io::Error::other("input too large"))?;
    }
}

fn verify(manifest: &str) -> u8 {
    let data = match fs::read_to_string(manifest) {
        Ok(data) => data,
        Err(error) => return report(manifest, error),
    };
    let mut success = true;
    let mut count = 0;
    for line in data.lines().filter(|line| !line.is_empty()) {
        let Some((digest, path)) = line.split_at_checked(64) else {
            eprintln!("sha256sum: {manifest}: invalid checksum line");
            return 1;
        };
        let Some(path) = path.strip_prefix("  ").or_else(|| path.strip_prefix(" *")) else {
            eprintln!("sha256sum: {manifest}: invalid checksum separator");
            return 1;
        };
        if path.is_empty() || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
            eprintln!("sha256sum: {manifest}: invalid checksum line");
            return 1;
        }
        count += 1;
        match hash(path) {
            Ok(sum)
                if sum
                    .iter()
                    .zip(digest.as_bytes().as_chunks::<2>().0)
                    .all(|(byte, hex)| {
                        let high = (hex[0] as char).to_digit(16).unwrap();
                        let low = (hex[1] as char).to_digit(16).unwrap();
                        u32::from(*byte) == (high << 4) | low
                    }) =>
            {
                println!("{path}: OK")
            }
            Ok(_) => {
                eprintln!("{path}: FAILED");
                success = false;
            }
            Err(error) => {
                report(path, error);
                success = false;
            }
        }
    }
    if count == 0 {
        eprintln!("sha256sum: {manifest}: no checksums");
    }
    u8::from(!success || count == 0)
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ExitCode::from(match args.as_slice() {
        [flag, manifest] if flag == "-c" => verify(manifest),
        paths if !paths.is_empty() && !paths[0].starts_with('-') => {
            let mut status = 0;
            for path in paths {
                match hash(path) {
                    Ok(sum) => {
                        for byte in sum {
                            print!("{byte:02x}");
                        }
                        println!("  {path}");
                    }
                    Err(error) => status = report(path, error),
                }
            }
            status
        }
        _ => {
            eprintln!("usage: sha256sum FILE... | sha256sum -c MANIFEST");
            2
        }
    })
}
