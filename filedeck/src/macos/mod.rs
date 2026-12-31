pub use filedeck_core::macos::defaults;
pub mod open;

#[cfg(target_os = "macos")]
pub fn set_standalone_icon() {
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::{NSBundle, NSData};

    // Finder and the Dock already use the icon declared by an app bundle.
    if NSBundle::mainBundle()
        .bundlePath()
        .to_string()
        .ends_with(".app")
    {
        return;
    }
    let main_thread = MainThreadMarker::new().expect("FileDeck starts on the main thread");
    let data = NSData::with_bytes(include_bytes!("../../assets/filedeck.svg"));
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(main_thread);
        // SAFETY: AppKit receives a non-null NSImage on the main thread.
        unsafe { app.setApplicationIconImage(Some(&image)) };
    }
}
