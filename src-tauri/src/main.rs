#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 4 && args[1] == "--cfpin-helper" {
        std::process::exit(app_lib::elevate::helper_main(&args[2], &args[3]));
    }
    app_lib::run();
}
