fn main() {
    let bios_path = env!("BIOS_PATH");
    println!("bios path is {}", bios_path);
    std::fs::copy(bios_path, "os.img").unwrap();
    println!("done");
}
