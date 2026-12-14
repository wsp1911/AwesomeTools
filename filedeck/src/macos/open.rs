use crate::app::Deck;
use gpui_kit::{Application, Context, Window};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel,
};
use objc2_foundation::{
    NSAppleEventDescriptor as Descriptor, NSAppleEventManager, NSObject, NSString, NSURL,
};
use smol::channel::{self, Receiver, Sender};
use std::{ffi::OsString, path::PathBuf};

type Target = (PathBuf, Option<OsString>);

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

fn send_reveal(item: &Descriptor, sender: &Sender<Target>) {
    if let Some(url) = item.fileURLValue()
        && let Some(request) = target(&url, true)
    {
        let _ = sender.try_send(request);
    }
}

define_class!(
    // SAFETY: NSObject has no additional subclassing requirements.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender<Target>]
    struct RevealHandler;

    impl RevealHandler {
        // NSAppleEventManager delivers the event and its optional reply on the main thread.
        #[unsafe(method(reveal:withReplyEvent:))]
        fn reveal(&self, event: &Descriptor, _reply: Option<&Descriptor>) {
            let Some(items) = event.paramDescriptorForKeyword(u32::from_be_bytes(*b"----")) else {
                return;
            };
            if items.descriptorType() == u32::from_be_bytes(*b"list") {
                for index in 1..=items.numberOfItems() {
                    if let Some(item) = items.descriptorAtIndex(index) {
                        send_reveal(&item, self.ivars());
                    }
                }
            } else {
                send_reveal(&items, self.ivars());
            }
        }
    }
);

pub struct Requests {
    receiver: Receiver<Target>,
    _handler: Retained<RevealHandler>,
}

// Register before Application::run. AppKit can deliver the launch event before
// applicationDidFinishLaunching, when there is no GPUI window yet.
pub fn listen(application: &Application) -> Requests {
    let (sender, receiver) = channel::unbounded();
    let main = MainThreadMarker::new().expect("GPUI starts on the main thread");
    let handler = RevealHandler::alloc(main).set_ivars(sender.clone());
    // SAFETY: NSObject.init and the registered two-argument selector match AppKit's signatures.
    let handler: Retained<RevealHandler> = unsafe { msg_send![super(handler), init] };
    unsafe {
        NSAppleEventManager::sharedAppleEventManager()
            .setEventHandler_andSelector_forEventClass_andEventID(
                &handler,
                sel!(reveal:withReplyEvent:),
                u32::from_be_bytes(*b"misc"),
                u32::from_be_bytes(*b"mvis"),
            );
    }
    application.on_open_urls(move |urls| {
        for value in urls {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(&value))
                && let Some(request) = target(&url, false)
            {
                let _ = sender.try_send(request);
            }
        }
    });
    Requests {
        receiver,
        _handler: handler,
    }
}

pub fn attach(
    requests: Requests,
    start: PathBuf,
    window: &Window,
    cx: &mut Context<Deck>,
) -> Target {
    let first = requests.receiver.try_recv().unwrap_or((start, None));
    cx.spawn_in(window, async move |this, cx| {
        let _handler = requests._handler;
        while let Ok((folder, reveal)) = requests.receiver.recv().await {
            if this
                .update_in(cx, |deck, window, cx| {
                    deck.open_external(folder, reveal, cx);
                    window.activate_window();
                    cx.activate(true);
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    first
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
        send_reveal(&Descriptor::descriptorWithFileURL(&url), &sender);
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
