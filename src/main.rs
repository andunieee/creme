use freya::prelude::{LaunchConfig, WindowConfig, launch};

fn main() {
    env_logger::init();
    // Opened with a `cop://` link while the app already runs: the running app opens it.
    let link = creme::links::link_in(std::env::args().skip(1));
    if link.as_deref().is_some_and(creme::links::forward) {
        return;
    }
    creme::links::listen();
    if let Some(link) = link {
        creme::links::deliver(link);
    }
    #[cfg(target_os = "macos")]
    creme::links::macos::install();
    creme::install_crypto_provider();
    launch(
        LaunchConfig::new().with_window(
            WindowConfig::new(creme::app)
                .with_title("Crème")
                .with_size(420., 820.),
        ),
    )
}
