fn main() {
    println!("cargo:rerun-if-env-changed=UPDATER_PUBKEY");
    // The program's icon in the taskbar and the file manager.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/app-icons/icon.ico");
        winresource::WindowsResource::new()
            .set_icon("assets/app-icons/icon.ico")
            .compile()
            .expect("embedding the Windows resources");
    }
}
