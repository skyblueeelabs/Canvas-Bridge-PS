fn main() {
    println!("cargo:rerun-if-changed=../uxp-bridge");
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    tauri_build::build()
}
