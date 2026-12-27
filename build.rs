fn main() {
    println!("cargo:rerun-if-changed=icono.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("icono.ico")
            .set("ProductName", "Óxido")
            .set("FileDescription", "Óxido")
            .compile()
            .expect("no se pudo incluir el icono");
    }
}
