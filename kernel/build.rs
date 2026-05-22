fn main() {
    let console = std::env::var_os("CARGO_BIN_FILE_REDOUBT_CONSOLE_redoubt-console")
        .expect("console artifact missing");
    println!(
        "cargo:rustc-env=REDOUBT_CONSOLE_PATH={}",
        console.to_string_lossy()
    );
}
