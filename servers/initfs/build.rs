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
    println!("cargo:rustc-link-arg=-s");
    println!("cargo:rerun-if-changed={}", ld.display());

    let hello = std::env::var_os("CARGO_BIN_FILE_REDOUBT_HELLO_redoubt-hello")
        .expect("hello artifact missing");
    println!(
        "cargo:rustc-env=REDOUBT_ELF_HELLO={}",
        PathBuf::from(hello).display()
    );
    let fault_test = std::env::var_os("CARGO_BIN_FILE_REDOUBT_FAULT_TEST_redoubt-fault-test")
        .expect("fault-test artifact missing");
    println!(
        "cargo:rustc-env=REDOUBT_ELF_FAULT_TEST={}",
        PathBuf::from(fault_test).display()
    );
}
