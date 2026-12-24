//! Sends Rust logs and panics to logcat under the tag `RustBrowser`.

use std::sync::Once;

pub(crate) fn init() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        #[cfg(target_os = "android")]
        android_logger::init_once(
            android_logger::Config::default()
                .with_tag("RustBrowser")
                .with_max_level(log::LevelFilter::Debug)
                .with_filter(
                    android_logger::FilterBuilder::new()
                        // Servo logs page URLs at info level, which would leave
                        // browsing history in the device log.
                        .parse("warn,browser_core=debug,browser_net=debug,browser_engine=debug,browser_ffi=debug")
                        .build(),
                ),
        );

        // The default hook prints to stderr, which Android discards.
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            log::error!("panic on thread {:?}: {info}", thread.name().unwrap_or("unnamed"));
            default_hook(info);
        }));
    });
}
