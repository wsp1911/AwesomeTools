use super::*;
use crate::archive::Format;

impl Deck {
    pub(super) fn prompt_compress(
        &self,
        paths: Rc<Vec<PathBuf>>,
        dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match paths.as_slice() {
            [path] if dir => files::label(path),
            [path] => path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            _ => t!("dialog.archive_name").into_owned(),
        };
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value(name, window, cx);
            state.select_all(window, cx);
            state
        });
        let owner = cx.entity();
        let first = Cell::new(true);
        let selected = Rc::new(Cell::new(0));
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            let (owner, paths, input) = (owner.clone(), paths.clone(), input.clone());
            let format = Format::ALL[selected.get()];
            let selected = selected.clone();
            dialog
                .entrance(DialogEntrance::None)
                .confirm()
                .title(SharedString::from(t!("dialog.compress")))
                .child(
                    column()
                        .gap(px(12.))
                        .child(
                            row()
                                .gap(px(6.))
                                .child(div().flex_1().min_w_0().child(Input::new(&input)))
                                .child(format!(".{}", format.extension())),
                        )
                        .child(
                            RadioGroup::horizontal("archive-format")
                                .children(["ZIP", "7z", "TAR.GZ", "TAR"])
                                .selected_index(Some(selected.get()))
                                .on_change(move |index, window, _| {
                                    selected.set(*index);
                                    window.refresh();
                                }),
                        ),
                )
                .cancel_text(t!("dialog.cancel"))
                .ok_text(t!("dialog.compress_ok"))
                .on_ok(move |_, _, cx| {
                    let name = input.read(cx).value().to_string();
                    if name.trim().is_empty() {
                        return false;
                    }
                    owner.update(cx, |deck, cx| {
                        deck.compress(paths.to_vec(), name, format, cx)
                    });
                    true
                })
        });
    }

    pub(super) fn show_properties(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_spawn(async move {
            let metadata = path.symlink_metadata();
            (path, metadata)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (path, result) = work.await;
            let _ =
                this.update_in(cx, |deck, window, cx| {
                    let metadata = match result {
                        Ok(metadata) => metadata,
                        Err(error) => {
                            deck.notice = t!("notice.operation_failed", error = error).into_owned();
                            cx.notify();
                            return;
                        }
                    };
                    let kind = if metadata.is_symlink() {
                        t!("file.symlink")
                    } else if metadata.is_dir() {
                        t!("file.folder")
                    } else if metadata.is_file() {
                        t!("file.generic")
                    } else {
                        t!("file.special")
                    };
                    let mut fields = vec![
                        (t!("column.name"), files::label(&path)),
                        (t!("properties.path"), path.display().to_string()),
                        (t!("column.kind"), kind.into_owned()),
                    ];
                    if metadata.is_file() {
                        fields.push((t!("column.size"), files::size(metadata.len())));
                    }
                    if let Ok(time) = metadata.modified() {
                        fields.push((t!("column.modified"), files::full_date(time)));
                    }
                    let colors = deck.appearance.palette;
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        dialog
                            .entrance(DialogEntrance::None)
                            .title(SharedString::from(t!("menu.properties")))
                            .child(column().gap(px(8.)).children(fields.iter().map(
                                |(key, value)| {
                                    row()
                                        .items_start()
                                        .gap(px(12.))
                                        .child(
                                            text(key.clone(), 13., colors.muted)
                                                .w(px(80.))
                                                .flex_shrink_0(),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_color(colors.ink)
                                                .child(value.clone()),
                                        )
                                },
                            )))
                            .ok_text(t!("dialog.ok"))
                    });
                });
        })
        .detach();
    }
}
