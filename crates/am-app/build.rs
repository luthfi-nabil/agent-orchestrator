//! Program icon and file properties for `agent-monitor.exe` (milestone 9, plan-m9.md 2.5).
//! Own art: `app/assets/icon.ico`. Only on Windows; elsewhere this does nothing.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon.ico");
    println!("cargo:rerun-if-changed=build.rs");
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.set("ProductName", "Agent Monitor");
        res.set("FileDescription", "Agent Monitor");
        res.set("CompanyName", "");
        res.set("LegalCopyright", "");
        if let Err(e) = res.compile() {
            // A build without the resource compiler still works; the program just has no icon.
            println!("cargo:warning=could not add the program icon: {e}");
        }
    }
}
