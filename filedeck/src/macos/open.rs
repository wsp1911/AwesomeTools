use crate::app::Deck;
use filedeck_core::macos::open::{Requests, Target};
use gpui_kit::{Application, Context, Window};

pub fn listen(application: &Application) -> Requests {
    let requests = Requests::listen(false);
    application.on_open_urls(requests.url_handler());
    requests
}

pub fn attach(requests: Requests, window: &Window, cx: &mut Context<Deck>) -> Option<Target> {
    let first = requests.receiver.try_recv().ok();
    cx.spawn_in(window, async move |this, cx| {
        let requests = requests;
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
