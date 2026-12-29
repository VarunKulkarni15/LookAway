fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/app.ico");
        res.set("ProductName", "Look Away");
        res.set("FileDescription", "Look Away - 20-20-20 Eye Rule & Screen Time");
        res.set("InternalName", "look-away");
        res.compile().expect("failed to compile Windows icon resource");
    }
}
