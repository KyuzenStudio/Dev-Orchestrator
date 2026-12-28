fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Dev Orchestrator")
        .set("FileDescription", "Dev Orchestrator")
        .compile()
        .expect("Windows SDK resource compiler required");
}
