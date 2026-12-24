//! Coloca o ícone e o nome dentro do arquivo do programa.
fn main() {
    println!("cargo:rerun-if-changed=assets/prism.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/prism.ico")
        .set_language(0x0416) // português do Brasil
        .set("ProductName", "Prism")
        .set("FileDescription", "Prism")
        .set("InternalName", "Prism")
        .set("OriginalFilename", "Prism.exe")
        .set("LegalCopyright", "© 2026 pedrovsst")
        .compile()
        .expect("não consegui colocar o ícone no programa");
}
