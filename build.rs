fn main() {
    // Fluent style: looks like Windows 11 and follows the light/dark setting.
    slint_build::compile_with_config(
        "ui/app.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent".into()),
    )
    .expect("Slint UI compile failed");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon_with_id("app.ico", "1");
        res.set("ProductName", "Claude Profiles");
        res.set("FileDescription", "Claude Profiles");
        res.compile().expect("Windows resource compile failed");
    }
}
