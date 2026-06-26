use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use redoubt_crypto::ed25519;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let r = match args.get(1).map(|s| s.as_str()) {
        Some("keygen") => cmd_keygen(&args[2..]),
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn usage() -> Result<(), String> {
    println!("usage:\n  redoubt-tools keygen --out <prefix>");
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
