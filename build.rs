fn main() -> std::io::Result<()> {
    println!("cargo::rustc-link-arg=/DELAYLOAD:dxgi.dll");
    println!("cargo::rustc-link-arg=delayimp.lib");
    println!("cargo::rerun-if-changed=assets/icon.ico");
    println!("cargo::rerun-if-changed=locales");
    winresource::WindowsResource::new()
        .set("ProductName", "RemoteNest")
        .set("FileDescription", "RemoteNest")
        .set_icon("assets/icon.ico")
        .compile()
}
