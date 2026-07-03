use std::path::PathBuf;

fn main() {
    let ld = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap())
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("userlib")
        .join("x86_64-user.ld");
    println!("cargo:rustc-link-arg=-T{}", ld.display());
    println!("cargo:rustc-link-arg=-no-pie");
    // stripped binaries keep the boot image small, the loader ignores debug sections anyway
    // but the spawn size limit counts the whole file
    println!("cargo:rustc-link-arg=-s");
    println!("cargo:rerun-if-changed={}", ld.display());
}
