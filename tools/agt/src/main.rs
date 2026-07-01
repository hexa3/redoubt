//! redoubt-tools: host side tools for making redoubt volumes and packages.
//!
//! commands:
//!   keygen   - make an ed25519 dev signing pair
//!   mkvol    - make/format the volume (store.img)
//!   inspect  - print volume/slot/audit state
//!
//! real signing keys should come from outside the repo, the dev pair under
//! keys/dev is only for qemu.

use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use redoubt_crypto::layout;
use redoubt_crypto::ed25519;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let r = match args.get(1).map(|s| s.as_str()) {
        Some("keygen") => cmd_keygen(&args[2..]),
        Some("mkvol") => cmd_mkvol(&args[2..]),
        Some("inspect") => cmd_inspect(&args[2..]),
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn usage() -> Result<(), String> {
    println!(
        "usage:\n  redoubt-tools keygen --out <prefix>\n  \
         redoubt-tools mkvol --image <img> [--size-mb N]\n  \
         redoubt-tools inspect --image <img>"
    );
    Ok(())
}

fn arg_of(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

struct Volume {
    file: std::fs::File,
    sectors: u64,
}

impl Volume {
    fn open(path: &Path) -> Result<Volume, String> {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("open {}: {e}", path.display()))?;
        let len = f.metadata().map_err(|e| e.to_string())?.len();
        Ok(Volume {
            file: f,
            sectors: len / layout::SECTOR as u64,
        })
    }

    fn create(path: &Path, sectors: u64) -> Result<Volume, String> {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .open(path)
            .map_err(|e| format!("create {}: {e}", path.display()))?;
        f.set_len(sectors * layout::SECTOR as u64)
            .map_err(|e| e.to_string())?;
        Ok(Volume { file: f, sectors })
    }

    fn read_lba(&mut self, lba: u64, _count: u64, buf: &mut [u8]) -> Result<(), String> {
        self.file
            .seek(SeekFrom::Start(lba * layout::SECTOR as u64))
            .and_then(|_| self.file.read_exact(buf))
            .map_err(|e| format!("read lba {lba}: {e}"))
    }

    fn write_lba(&mut self, lba: u64, buf: &[u8]) -> Result<(), String> {
        self.file
            .seek(SeekFrom::Start(lba * layout::SECTOR as u64))
            .and_then(|_| self.file.write_all(buf))
            .map_err(|e| format!("write lba {lba}: {e}"))
    }

    fn flush(&mut self) -> Result<(), String> {
        self.file.sync_all().map_err(|e| e.to_string())
    }
}

const FACTORY_CONFIG: &str = "hostname=redoubt-dev-01\n";

fn cmd_keygen(args: &[String]) -> Result<(), String> {
    let out = arg_of(args, "--out").ok_or("keygen needs --out <prefix>")?;
    let prefix = PathBuf::from(&out);
    if let Some(parent) = prefix.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("create {}: {e}", parent.display()))?;
    }
    let seed_path = PathBuf::from(format!("{out}.seed"));
    let pub_path = PathBuf::from(format!("{out}.pub"));
    if seed_path.exists() || pub_path.exists() {
        return Err(format!(
            "refusing to overwrite existing key material at {}",
            prefix.display()
        ));
    }
    let seed: [u8; 32] = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| {
            let mut b = [0u8; 32];
            f.read_exact(&mut b)?;
            Ok(b)
        })
        .map_err(|e| format!("entropy: {e}"))?;
    let public = ed25519::public_from_seed(&seed);
    let mut seed_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&seed_path)
        .map_err(|e| format!("create {}: {e}", seed_path.display()))?;
    seed_file
        .write_all((hex_encode(&seed) + "\n").as_bytes())
        .map_err(|e| format!("write {}: {e}", seed_path.display()))?;
    let mut pub_file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pub_path)
        .map_err(|e| format!("create {}: {e}", pub_path.display()))?;
    pub_file
        .write_all((hex_encode(&public) + "\n").as_bytes())
        .map_err(|e| format!("write {}: {e}", pub_path.display()))?;
    println!(
        "wrote {}.seed (keep private) and {}.pub",
        Path::new(&out).display(),
        Path::new(&out).display()
    );
    Ok(())
}

// ------------------------------------------------------------------ mkvol

fn cmd_mkvol(args: &[String]) -> Result<(), String> {
    let image = arg_of(args, "--image").ok_or("mkvol needs --image")?;
    let size_mb: u64 = match arg_of(args, "--size-mb") {
        Some(s) => s.parse().map_err(|_| "bad --size-mb")?,
        None => 16,
    };
    let sectors = size_mb * 1024 * 1024 / layout::SECTOR as u64;
    let path = PathBuf::from(&image);
    let mut vol = if path.exists() {
        // don't wipe a volume that's already formatted
        let mut v = Volume::open(&path)?;
        let mut sb = [0u8; layout::SECTOR];
        v.read_lba(0, 1, &mut sb)?;
        if &sb[0..8] == layout::SB_MAGIC {
            return Err(format!("{image} is already formatted; delete it first"));
        }
        v
    } else {
        Volume::create(&path, sectors)?
    };

    // volume key from host randomness
    let vol_key: [u8; 32] = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| {
            let mut b = [0u8; 32];
            f.read_exact(&mut b)?;
            Ok(b)
        })
        .map_err(|e| format!("entropy: {e}"))?;
    let generation: u64 = 1;

    // superblock: slot A active
    let mut sb = [0u8; layout::SECTOR];
    layout::write_superblock(&mut sb, Some(layout::SlotId::A), generation, 0, &vol_key);
    vol.write_lba(layout::SUPERBLOCK_LBA, &sb)?;

    // empty runtime config with hostname default
    let mut cfg = [0u8; layout::SECTOR];
    layout::write_config(&mut cfg, 0, FACTORY_CONFIG.as_bytes(), &vol_key);
    vol.write_lba(layout::CONFIG_LBA, &cfg)?;
    vol.flush()?;
    println!("formatted {image}: {size_mb} MiB");
    Ok(())
}

fn cmd_inspect(args: &[String]) -> Result<(), String> {
    let image = arg_of(args, "--image").ok_or("inspect needs --image")?;
    let mut vol = Volume::open(Path::new(&image))?;
    let mut sec = [0u8; layout::SECTOR];

    vol.read_lba(0, 1, &mut sec)?;
    if &sec[0..8] != layout::SB_MAGIC {
        println!("unformatted volume");
        return Ok(());
    }
    let (active, ga, gb) = layout::parse_superblock(&sec).ok_or("bad superblock version")?;
    let mut vol_key = [0u8; 32];
    vol_key.copy_from_slice(&sec[layout::SB_KEY_OFF..layout::SB_KEY_OFF + 32]);
    println!(
        "superblock: active={} genA={ga} genB={gb} mac_ok={}",
        active
            .map(|s| match s {
                layout::SlotId::A => "A",
                layout::SlotId::B => "B",
            })
            .unwrap_or("none"),
        layout::superblock_valid(&vol_key, &sec),
    );
    Ok(())
}
