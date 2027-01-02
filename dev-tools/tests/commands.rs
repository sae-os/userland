//! Run the actual command line tools against disposable files on the host.
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

struct Fixture(PathBuf);

impl Fixture {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("saeos-{name}-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, program: &str, args: &[&str], status: i32) -> String {
        let output = Command::new(program)
            .args(args)
            .current_dir(&self.0)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(status), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn checksum_files_and_manifests() {
    let f = Fixture::new("checksum");
    let sha = env!("CARGO_BIN_EXE_sha256sum");
    let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    fs::write(f.0.join("a file"), "abc").unwrap();
    let text = f.run(sha, &["a file"], 0);
    assert_eq!(text, format!("{digest}  a file\n"));
    let manifest = f.0.join("sums");
    fs::write(
        &manifest,
        format!("{text}{} *a file\n", digest.to_uppercase()),
    )
    .unwrap();
    assert_eq!(f.run(sha, &["-c", "sums"], 0), "a file: OK\na file: OK\n");
    fs::write(f.0.join("a file"), "changed").unwrap();
    f.run(sha, &["-c", "sums"], 1);
    for invalid in ["", "too short", &format!("{digest} ?a file")] {
        fs::write(&manifest, invalid).unwrap();
        f.run(sha, &["-c", "sums"], 1);
    }
    f.run(sha, &["missing"], 1);
    f.run(sha, &[], 2);
}

// A single regular file, padded to a block, then two zero blocks.
fn archive(name: &str) -> Vec<u8> {
    let mut tar = [0u8; 2048];
    tar[..name.len()].copy_from_slice(name.as_bytes());
    tar[100..107].copy_from_slice(b"0000755");
    tar[124..135].copy_from_slice(b"00000000003");
    tar[148..156].fill(b' ');
    tar[156] = b'0';
    let sum: usize = tar[..512].iter().map(|&b| usize::from(b)).sum();
    tar[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    tar[512..515].copy_from_slice(b"abc");
    let mut gzip = vec![31, 139, 8, 0, 0, 0, 0, 0, 0, 3];
    gzip.extend(miniz_oxide::deflate::compress_to_vec(&tar, 1));
    let mut crc = !0u32;
    for byte in tar {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ ((crc & 1).wrapping_neg() & 0xedb8_8320);
        }
    }
    gzip.extend((!crc).to_le_bytes());
    gzip.extend((tar.len() as u32).to_le_bytes());
    gzip
}

#[test]
fn extraction_checks_paths_modes_and_integrity() {
    let f = Fixture::new("extract");
    let tar = env!("CARGO_BIN_EXE_tar");
    let args = ["-xzf", "input.gz", "-C", "out"];
    fs::create_dir(f.0.join("out")).unwrap();
    let input = f.0.join("input.gz");
    fs::write(&input, archive("file")).unwrap();
    f.run(tar, &args, 0);
    let file = f.0.join("out/file");
    assert_eq!(fs::read(&file).unwrap(), b"abc");
    assert_eq!(
        fs::metadata(file).unwrap().permissions().mode() & 0o777,
        0o755
    );
    fs::write(&input, archive("../outside")).unwrap();
    f.run(tar, &args, 1);
    assert!(!f.0.join("outside").exists());
    let mut corrupt = archive("bad");
    let crc = corrupt.len() - 8;
    corrupt[crc] ^= 1;
    fs::write(input, corrupt).unwrap();
    f.run(tar, &args, 1);
    assert!(!f.0.join("out/bad").exists());
    f.run(tar, &[], 2);
}
