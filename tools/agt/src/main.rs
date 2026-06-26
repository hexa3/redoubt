use std::io::Read;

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
    let seed: [u8; 32] = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| {
            let mut b = [0u8; 32];
            f.read_exact(&mut b)?;
            Ok(b)
        })
        .map_err(|e| format!("entropy: {e}"))?;
    let public = ed25519::public_from_seed(&seed);
    std::fs::write(format!("{out}.seed"), hex_encode(&seed) + "\n").map_err(|e| e.to_string())?;
    std::fs::write(format!("{out}.pub"), hex_encode(&public) + "\n").map_err(|e| e.to_string())?;
    println!("wrote {out}.seed and {out}.pub");
    Ok(())
}
