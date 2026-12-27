//! Coloca o ícone e o nome dentro do arquivo do programa.
fn main() {
    println!("cargo:rerun-if-changed=assets/prism.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/prism.ico")
        .set_language(0x0416) // português do Brasil
        .set("ProductName", "Prism")
        .set("FileDescription", "Prism Central")
        .set("InternalName", "Prism")
        .compile()
        .expect("não consegui colocar o ícone no programa");
}
