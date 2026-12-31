use super::Deck;
use filedeck_core::app::session::{self, WindowSize};
use gpui_kit::{Context, Pixels, Size, Window, component::WindowExt, px};
use rust_i18n::t;
pub use session::{DEFAULT_WINDOW_SIZE, Session};
use std::{io, time::Duration};

pub const DEFAULT_SIDEBAR_WIDTH: Pixels = px(session::DEFAULT_SIDEBAR_WIDTH);
pub const MIN_SIDEBAR_WIDTH: Pixels = px(session::MIN_SIDEBAR_WIDTH);
pub const MIN_OPEN_PREVIEW: Pixels = px(session::MIN_OPEN_PREVIEW);

pub(super) struct SessionStore {
    window_size: Size<Pixels>,
    last_session: Option<Session>,
    save_task: Option<gpui_kit::Task<()>>,
}

impl SessionStore {
    pub(super) fn new(window_size: Size<Pixels>) -> Self {
        Self {
            window_size,
            last_session: None,
            save_task: None,
        }
    }

    fn save(&mut self, current: Session) -> io::Result<()> {
        if self.last_session.as_ref() != Some(&current) {
            current.save()?;
            self.last_session = Some(current);
        }
        Ok(())
    }
}

impl Deck {
    pub(super) fn track_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_bounds(window, |deck, window, cx| {
            let size = window.window_bounds().get_bounds().size;
            if size != deck.session.window_size && size.width > px(0.) && size.height > px(0.) {
                deck.session.window_size = size;
                cx.notify();
            }
        })
        .detach();
        // Coalesce drag events. Only a change to persisted fields writes a file.
        let handle = window.window_handle();
        cx.observe_self(move |deck, cx| {
            let delay = cx.background_executor().timer(Duration::from_millis(400));
            deck.session.save_task = Some(cx.spawn(async move |this, cx| {
                delay.await;
                let _ = this.update(cx, |deck, cx| {
                    if let Err(e) = deck.save_session() {
                        let _ = handle.update(cx, |_, window, cx| {
                            window.push_notification(
                                t!("notice.layout_save", error = e).into_owned(),
                                cx,
                            );
                        });
                    }
                });
            }));
        })
        .detach();
        cx.on_release(|deck, _| {
            if let Err(e) = deck.save_session() {
                eprintln!("{}", t!("notice.layout_save", error = e));
            }
        })
        .detach();
    }

    fn save_session(&mut self) -> io::Result<()> {
        let size = self.session.window_size;
        let current = Session::capture(
            &self.workspace,
            WindowSize {
                width: size.width.into(),
                height: size.height.into(),
            },
            self.sidebar.width.into(),
        );
        self.session.save(current)
    }
}
