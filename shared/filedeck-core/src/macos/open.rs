use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_foundation::{
    NSAppleEventDescriptor as Descriptor, NSAppleEventManager, NSNotification,
    NSNotificationCenter, NSObject, NSString, NSURL,
};
use smol::channel::{self, Receiver, Sender};
use std::{ffi::OsString, path::PathBuf};

pub type Target = (PathBuf, Option<OsString>);

fn target(url: &NSURL, reveal: bool) -> Option<Target> {
    if !url.isFileURL() {
        return None;
    }
    let path = url.filePathURL()?.to_file_path()?;
    if !path.is_absolute() {
        return None;
    }
    // NSWorkspace may send an ordinary open event even for "Show in Finder".
    if (reveal || !(url.hasDirectoryPath() || path.is_dir()))
        && let (Some(parent), Some(name)) = (path.parent(), path.file_name())
    {
        return Some((parent.to_owned(), Some(name.to_owned())));
    }
    Some((path, None))
}

fn send_item(item: &Descriptor, sender: &Sender<Target>, reveal: bool) {
    if let Some(url) = item.fileURLValue()
        && let Some(request) = target(&url, reveal)
    {
        let _ = sender.try_send(request);
    }
}

define_class!(
    // SAFETY: NSObject has no additional subclassing requirements.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender<Target>]
    struct FileDeckOpenHandler;

    impl FileDeckOpenHandler {
        #[unsafe(method(willFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            // SAFETY: the selector accepts the event and an optional reply descriptor.
            unsafe {
                NSAppleEventManager::sharedAppleEventManager()
                    .setEventHandler_andSelector_forEventClass_andEventID(
                        self,
                        sel!(openDocuments:withReplyEvent:),
                        u32::from_be_bytes(*b"aevt"),
                        u32::from_be_bytes(*b"odoc"),
                    );
            }
        }

        // NSAppleEventManager delivers the event and its optional reply on the main thread.
        #[unsafe(method(reveal:withReplyEvent:))]
        fn reveal(&self, event: &Descriptor, _reply: Option<&Descriptor>) {
            send_items(event, self.ivars(), true);
        }
        #[unsafe(method(openDocuments:withReplyEvent:))]
        fn open_documents(&self, event: &Descriptor, _reply: Option<&Descriptor>) {
            send_items(event, self.ivars(), false);
        }
    }
);
fn send_items(event: &Descriptor, sender: &Sender<Target>, reveal: bool) {
    let Some(items) = event.paramDescriptorForKeyword(u32::from_be_bytes(*b"----")) else {
        return;
    };
    if items.descriptorType() == u32::from_be_bytes(*b"list") {
        for index in 1..=items.numberOfItems() {
            if let Some(item) = items.descriptorAtIndex(index) {
                send_item(&item, sender, reveal);
            }
        }
    } else {
        send_item(&items, sender, reveal);
    }
}

pub struct Requests {
    pub receiver: Receiver<Target>,
    sender: Sender<Target>,
    _handler: Retained<FileDeckOpenHandler>,
}

impl Requests {
    /// Install before the event loop. GPUI supplies its own open-URL handler.
    pub fn listen(open_documents: bool) -> Self {
        let (sender, receiver) = channel::unbounded();
        let main = MainThreadMarker::new().expect("FileDeck starts on the main thread");
        let handler = FileDeckOpenHandler::alloc(main).set_ivars(sender.clone());
        // SAFETY: NSObject.init and the registered two-argument selector match AppKit's signatures.
        let handler: Retained<FileDeckOpenHandler> = unsafe { msg_send![super(handler), init] };
        unsafe {
            NSAppleEventManager::sharedAppleEventManager()
                .setEventHandler_andSelector_forEventClass_andEventID(
                    &handler,
                    sel!(reveal:withReplyEvent:),
                    u32::from_be_bytes(*b"misc"),
                    u32::from_be_bytes(*b"mvis"),
                );
        }

        if open_documents {
            // AppKit installs its own odoc handler during startup. Replace it just
            // before the first open event, once the native event loop is ready.
            // SAFETY: AppKit delivers this notification on the main thread. Requests
            // retains the observer for the lifetime of the application.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    &handler,
                    sel!(willFinishLaunching:),
                    Some(objc2_app_kit::NSApplicationWillFinishLaunchingNotification),
                    None,
                );
            }
        }
        Self {
            receiver,
            sender,
            _handler: handler,
        }
    }
    pub fn url_handler(&self) -> impl Fn(Vec<String>) + 'static + use<> {
        let sender = self.sender.clone();
        move |urls| {
            for value in urls {
                if let Some(url) = NSURL::URLWithString(&NSString::from_str(&value))
                    && let Some(request) = target(&url, false)
                {
                    let _ = sender.try_send(request);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_decoded_once_and_web_urls_are_ignored() {
        let url = NSURL::URLWithString(&NSString::from_str(
            "file:///tmp/%E4%B8%AD%E6%96%87%20%2523%20%23.txt",
        ))
        .unwrap();
        assert_eq!(
            target(&url, false),
            Some(("/tmp".into(), Some("中文 %23 #.txt".into())))
        );
        let web = NSURL::URLWithString(&NSString::from_str("https://example.com/")).unwrap();
        assert!(target(&web, false).is_none());
    }

    #[test]
    fn opens_folders_but_reveals_their_entry_on_explicit_reveal() {
        let dir = tempfile::tempdir().unwrap();
        let url = NSURL::from_directory_path(dir.path()).unwrap();
        assert_eq!(target(&url, false), Some((dir.path().to_owned(), None)));
        let (sender, receiver) = channel::unbounded();
        send_item(&Descriptor::descriptorWithFileURL(&url), &sender, true);
        assert_eq!(
            receiver.try_recv().unwrap(),
            (
                dir.path().parent().unwrap().to_owned(),
                Some(dir.path().file_name().unwrap().to_owned()),
            )
        );
        let root = NSURL::from_directory_path("/").unwrap();
        assert_eq!(target(&root, true), Some(("/".into(), None)));
    }
}
