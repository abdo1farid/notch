// Gives notch.exe its icon.
fn main() {
    println!("cargo:rerun-if-changed=logo.ico");
    winresource::WindowsResource::new()
        .set_icon("logo.ico")
        .compile()
        .expect("could not embed the icon");
}
