fn main() {
    let console = std::env::var_os("CARGO_BIN_FILE_REDOUBT_CONSOLE_redoubt-console")
        .expect("console artifact missing");
    println!(
        "cargo:rustc-env=REDOUBT_CONSOLE_PATH={}",
        console.to_string_lossy()
    );
    let hello = std::env::var_os("CARGO_BIN_FILE_REDOUBT_HELLO_redoubt-hello")
        .expect("hello artifact missing");
    println!(
        "cargo:rustc-env=REDOUBT_HELLO_PATH={}",
        hello.to_string_lossy()
    );
}
