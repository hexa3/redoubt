use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let kernel = PathBuf::from(
        std::env::var_os("CARGO_BIN_FILE_REDOUBT_KERNEL_redoubt-kernel")
            .expect("kernel artifact dependency missing"),
    );

    let bios_path = out_dir.join("bios.img");
    bootloader::BiosBoot::new(&kernel)
        .create_disk_image(&bios_path)
        .unwrap();

    // uefi: a gpt disk image (for usb sticks and qemu/ovmf) and also a loose
    // folder with the loader (`bootloader`) and `kernel-x86_64`.
    let uefi_path = out_dir.join("uefi.img");
    let uefi = bootloader::UefiBoot::new(&kernel);
    uefi.create_disk_image(&uefi_path).unwrap();
    let uefi_dir = out_dir.join("uefi-files");
    uefi.create_pxe_tftp_folder(&uefi_dir).unwrap();

    println!("cargo:rustc-env=REDOUBT_BIOS_PATH={}", bios_path.display());
    println!("cargo:rustc-env=REDOUBT_UEFI_PATH={}", uefi_path.display());
    println!("cargo:rustc-env=REDOUBT_UEFI_DIR={}", uefi_dir.display());
}
