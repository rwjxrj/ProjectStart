mod application;
mod domain;
mod infrastructure;
mod interfaces;

/// 组合根：所有退出码由 CLI 层算好，这里只负责退出。
fn main() {
    std::process::exit(interfaces::cli::run());
}