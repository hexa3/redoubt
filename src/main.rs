use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));

    let bios = root.join("redoubt-bios.img");
    std::fs::copy(env!("REDOUBT_BIOS_PATH"), &bios).unwrap();
    println!("{}", bios.display());

    let uefi = root.join("redoubt-uefi.img");
    std::fs::copy(env!("REDOUBT_UEFI_PATH"), &uefi).unwrap();
    println!("{}", uefi.display());

    // loose uefi files, for copying onto an EFI partition that already exists
    let dir = root.join("target").join("uefi-esp");
    std::fs::create_dir_all(&dir).unwrap();
    let src = Path::new(env!("REDOUBT_UEFI_DIR"));
    std::fs::copy(src.join("bootloader"), dir.join("redoubt.efi")).unwrap();
    std::fs::copy(src.join("kernel-x86_64"), dir.join("kernel-x86_64")).unwrap();
    println!("{}", dir.display());
}
