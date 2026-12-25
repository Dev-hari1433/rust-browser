//! Sends Rust logs and panics to logcat under the tag `RustBrowser`.

use std::any::Any;
use std::sync::Once;

use browser_core::CrashReports;

/// Panics also leave a report in `reports`, for the next launch.
pub(crate) fn init(reports: CrashReports) {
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
            let place = info.location().map(ToString::to_string).unwrap_or_default();
            let thread = thread.name().unwrap_or("unnamed");
            let details = format!("at {place}\non thread {thread}");
            if let Err(error) = reports.write("rust", message(info.payload()), &details) {
                log::error!("could not write a crash report: {error}");
            }
            default_hook(info);
        }));
    });
}

fn message(payload: &(dyn Any + Send)) -> &str {
    let text = payload.downcast_ref::<&str>().copied();
    text.or_else(|| payload.downcast_ref::<String>().map(String::as_str)).unwrap_or("panic")
}
