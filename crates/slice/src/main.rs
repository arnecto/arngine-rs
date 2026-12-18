use engine::window::{self, WindowConfig};

fn main() {
    let config = WindowConfig {
        title: "slice".to_string(),
        width: 1280,
        height: 720,
    };
    if let Err(err) = window::run(config) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}
