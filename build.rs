fn main() {
    // Icono y datos del .exe en Windows
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rustify.ico");
        res.set("ProductName", "Rustify");
        res.set("FileDescription", "Rustify");
        res.set("CompanyName", "Juanfran");
        let _ = res.compile();
    }
}
