use freya::prelude::{LaunchConfig, WindowConfig, launch};

fn main() {
    env_logger::init();
    creme::install_crypto_provider();
    launch(
        LaunchConfig::new().with_window(
            WindowConfig::new(creme::app)
                .with_title("Crème")
                .with_size(420., 820.),
        ),
    )
}
