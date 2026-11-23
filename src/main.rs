use freya::prelude::{
    LaunchConfig,
    WindowConfig,
    launch,
};

fn main() {
    env_logger::init();
    launch(
        LaunchConfig::new().with_window(
            WindowConfig::new(creme::app)
                .with_title("Crème")
                .with_size(420., 820.),
        ),
    )
}
