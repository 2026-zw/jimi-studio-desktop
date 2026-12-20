#![windows_subsystem = "windows"]

mod backend;
mod capture;
mod http_tester;
mod maintenance;
mod mirror;
mod studio;
mod studio_http;
mod update;
mod window;

fn main() {
    if let Err(error) = window::run() {
        window::report_error(std::ptr::null_mut(), &error.to_string());
    }
}
