fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "Rustydex — Rusty Drop");
        res.set("FileDescription", "Fast LAN file sharing with QR code");
        let _ = res.compile();
    }
}
