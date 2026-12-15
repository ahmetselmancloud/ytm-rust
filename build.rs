fn main() {
    winresource::WindowsResource::new().set_icon("assets/icon.ico").compile().expect("icon could not be embedded");
}
