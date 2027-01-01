fn main() {
    // проверка окон (`main_window::tests::main_window_lifecycle`) тянет в exe тестов весь Tauri,
    // а ему нужны «общие элементы управления» 6-й версии: у обычной программы манифест свой,
    // у тестов его нет — без него exe не запускается
    if std::env::var_os("CARGO_FEATURE_WINDOW_TEST").is_some() {
        println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg=/MANIFESTDEPENDENCY:type='win32' name='Microsoft.Windows.Common-Controls' version='6.0.0.0' processorArchitecture='*' publicKeyToken='6595b64144ccf1df' language='*'");
    }
    tauri_build::build()
}
