//! Review staged files before sending them, without leaving the chat's composer.

use egui::{Align, Frame, Layout, Margin, Rect, Sense, Stroke, Vec2, vec2};

use crate::app::{App, Pending, Staged};
use crate::bidi::{PainterExt as _, ResponseExt as _};
use crate::model::Action;
use crate::theme::{self, Icon};

use super::focus::{Stop, TabStop};
use super::widgets;

const TILE: f32 = 56.0;

/// Keep each chat and account's file selection independent.
fn selection_key(app: &App) -> egui::Id {
    egui::Id::unique(("attachment-review", &app.account().id, &app.open_chat))
}

/// Resolve the selected attachment by identity after additions and removals.
fn selected(app: &App, ctx: &egui::Context) -> usize {
    let id = ctx.data(|data| data.get_temp::<u64>(selection_key(app)));
    app.pending
        .iter()
        .position(|item| Some(item.id) == id)
        .unwrap_or(0)
}

/// Name a file without exposing its directory.
fn file_name(item: &Pending) -> String {
    match item {
        Pending::Picture { .. } => String::new(),
        Pending::File(path) | Pending::Document(path) => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

/// Only photos sent as photos may enter the cropper.
fn editable(item: &Pending) -> bool {
    match item {
        Pending::Picture { .. } => true,
        Pending::File(path) => Pending::is_picture_file(path),
        Pending::Document(_) => false,
    }
}

/// Reuses one bounded preview texture for a pasted picture, in its tile and on the stage.
fn image(ui: &egui::Ui, staged: &mut Staged) -> Option<egui::Image<'static>> {
    match &mut staged.item {
        Pending::Picture {
            width,
            height,
            rgba,
            texture,
        } => {
            if texture.is_none()
                && let Some(image) = &staged.preview
            {
                *texture = Some(ui.ctx().load_texture(
                    format!("pending-picture-{}", staged.id),
                    std::sync::Arc::clone(image),
                    egui::TextureOptions::LINEAR,
                ));
            }
            if texture.is_none() {
                // Larger buffers are resized by the backend before the UI sees them.
                if *width > crate::backend::picture_edit::PREVIEW_SIDE
                    || *height > crate::backend::picture_edit::PREVIEW_SIDE
                {
                    return None;
                }
                *texture = Some(ui.ctx().load_texture(
                    format!("pending-picture-{}", staged.id),
                    egui::ColorImage::from_rgba_unmultiplied([*width, *height], rgba),
                    egui::TextureOptions::LINEAR,
                ));
            }
            let handle = texture.as_ref().expect("prepared above");
            Some(egui::Image::from_texture(handle))
        }
        Pending::File(path) if Pending::is_picture_file(path) => {
            Some(widgets::file_image(ui, path))
        }
        _ => None,
    }
}

/// Bottom file strip and Send. The composer consumes the click through its normal send path.
pub fn bar(app: &mut App, ui: &mut egui::Ui) -> bool {
    let palette = app.palette;
    let selection_key = selection_key(app);
    let selected = selected(app, ui.ctx());
    let locale = app.locale;
    let mut send = false;
    let mut remove = None;
    let mut add = false;
    egui::Panel::bottom("attachment-review-strip")
        .show_separator_line(false)
        .resizable(false)
        .exact_size(TILE + 12.0)
        .frame(
            Frame::new()
                .fill(palette.surface)
                // In line with the caption field above it.
                .inner_margin(Margin {
                    left: 8,
                    right: 8,
                    top: 2,
                    bottom: 10,
                }),
        )
        .show(ui, |ui| {
            // Rows as tall as a tile: a shorter centred row pushes tiles down
            // and off the bottom of the panel.
            let row = vec2(ui.available_width(), TILE);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                let width = (ui.available_width() - 60.0).max(0.0);
                ui.allocate_ui_with_layout(
                    vec2(width, TILE),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        egui::ScrollArea::horizontal()
                            .id_salt("pending-files")
                            .max_height(TILE)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                                    for (index, item) in app.pending.iter_mut().enumerate() {
                                        let (clicked, removed) = tile(
                                            ui,
                                            &palette,
                                            item,
                                            index,
                                            index == selected,
                                            locale,
                                        );
                                        if removed {
                                            remove = Some(index);
                                        } else if clicked {
                                            ui.ctx().data_mut(|data| {
                                                data.insert_temp(selection_key, item.id)
                                            });
                                        }
                                    }
                                    let button = add_tile(ui, &palette);
                                    button.widget_info(|| {
                                        egui::WidgetInfo::labeled(
                                            egui::Role::Button,
                                            true,
                                            crate::i18n::gettext(locale, "Add attachments"),
                                        )
                                    });
                                    add = button
                                        .bidi_hover_text(crate::i18n::gettext(
                                            locale,
                                            "Add attachments",
                                        ))
                                        .clicked();
                                });
                            });
                    },
                );
                send = theme::circle_button(
                    ui,
                    Icon::Send,
                    44.0,
                    palette.accent,
                    palette.accent_hover,
                    palette.on_accent,
                    crate::i18n::gettext(app.locale, "Send").as_ref(),
                )
                .tab_stop(Stop::Send)
                .clicked();
            });
        });
    if let Some(index) = remove {
        app.actions.push(Action::RemovePending(index));
    }
    if add {
        app.actions.push(Action::Attach { documents: false });
    }
    send
}

/// The tile after the files, the same size, that adds another.
fn add_tile(ui: &mut egui::Ui, palette: &theme::Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click());
    let response = response.tab_stop(Stop::ReviewAdd);
    theme::reveal_focus(&response);
    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || response.has_focus();
        ui.painter().rect(
            rect,
            6.0,
            if hovered {
                palette.surface_hover
            } else {
                egui::Color32::TRANSPARENT
            },
            Stroke::new(1.0, palette.secondary.gamma_multiply(0.5)),
            egui::StrokeKind::Inside,
        );
        theme::paint_icon(
            ui,
            Icon::Plus,
            Rect::from_center_size(rect.center(), Vec2::splat(22.0)),
            22.0,
            if hovered {
                palette.text
            } else {
                palette.secondary
            },
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A visible tile selects its file; its corner button removes only that file.
fn tile(
    ui: &mut egui::Ui,
    palette: &theme::Palette,
    item: &mut Staged,
    index: usize,
    selected: bool,
    locale: crate::i18n::Locale,
) -> (bool, bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::click());
    let response = response.tab_stop(Stop::ReviewFile(index));
    theme::reveal_focus(&response);
    let name = file_name(&item.item);
    let label = if name.is_empty() {
        crate::i18n::gettext(locale, "Photo {}").replace("{}", &(index + 1).to_string())
    } else {
        format!(
            "{}: {name}",
            crate::i18n::gettext(locale, "Attachment {}").replace("{}", &(index + 1).to_string())
        )
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &label));
    if !ui.is_rect_visible(rect) {
        return (false, false);
    }
    ui.painter().rect_filled(rect, 6.0, palette.surface_hover);
    if let Some(image) = image(ui, item) {
        image
            .fit_to_exact_size(rect.size() - Vec2::splat(8.0))
            .corner_radius(4.0)
            .paint_at(ui, rect.shrink(4.0));
    } else if let Pending::File(path) = &item.item
        && Pending::is_video_file(path)
    {
        if let Some(texture) = video_poster_texture(ui.ctx(), path) {
            let inner = rect.shrink(4.0);
            let fit = super::conversation::fit_within(texture.resolution_vec2(), inner);
            super::conversation::paint_texture(
                ui,
                fit,
                texture.id(),
                Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                4.0,
            );
            let disc = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
            ui.painter()
                .circle_filled(disc.center(), 10.0, egui::Color32::from_black_alpha(150));
            theme::paint_icon(ui, Icon::Play, disc, 10.0, egui::Color32::WHITE);
        } else {
            theme::paint_icon(ui, Icon::Video, rect, 24.0, palette.secondary);
        }
    } else {
        theme::paint_icon(ui, Icon::FileText, rect, 24.0, palette.secondary);
    }
    if selected {
        ui.painter().rect_stroke(
            rect,
            6.0,
            Stroke::new(2.0, palette.accent),
            egui::StrokeKind::Inside,
        );
    }
    let mut removed = false;
    if response.hovered() || response.has_focus() || selected {
        let close = Rect::from_min_size(rect.right_top() + vec2(-20.0, 0.0), Vec2::splat(20.0));
        let close_response = ui
            .interact(
                close,
                ui.scope_id().with(("unstage", item.id)),
                Sense::click(),
            )
            .tab_stop(Stop::ReviewRemove(index));
        close_response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                true,
                crate::i18n::gettext(locale, "Remove attachment"),
            )
        });
        ui.painter()
            .circle_filled(close.center(), 10.0, palette.overlay);
        theme::paint_icon(ui, Icon::X, close, 12.0, palette.text);
        removed = close_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked();
    }
    let clicked = response.clicked();
    response
        .bidi_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    (clicked, removed)
}

/// Large selected file, below the chat header and above its existing caption field.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let palette = app.palette;
    let selected = selected(app, ui.ctx());
    let Some(item) = app.pending.get_mut(selected) else {
        return;
    };
    let target = item.id;
    let can_edit = editable(&item.item);
    let name = file_name(&item.item);
    let mut edit = false;
    let mut close = false;
    ui.painter()
        .rect_filled(ui.available_rect_before_wrap(), 0.0, palette.surface);
    ui.add_space(6.0);
    super::mirror::horizontal(ui, super::mirror::rtl(ui.ctx()), |ui| {
        ui.with_layout(super::mirror::from_end(ui, Align::Center), |ui| {
            ui.add_space(8.0);
            close = theme::icon_button(
                ui,
                Icon::X,
                20.0,
                palette.secondary,
                palette.text,
                &crate::i18n::gettext(app.locale, "Discard attachments"),
            )
            .tab_stop(Stop::ReviewClose)
            .clicked();
            if can_edit {
                edit = theme::icon_button(
                    ui,
                    Icon::Pencil,
                    20.0,
                    palette.secondary,
                    palette.text,
                    &crate::i18n::gettext(app.locale, "Edit picture"),
                )
                .tab_stop(Stop::ReviewEdit)
                .clicked();
            }
        });
    });
    let rect = ui.available_rect_before_wrap().shrink(20.0);
    let mut video_action: Option<Action> = None;
    if rect.is_positive() {
        let video_path = match &item.item {
            Pending::File(path) if Pending::is_video_file(path) => Some(path.clone()),
            _ => None,
        };
        if let Some(image) = image(ui, item) {
            if let Ok(egui::load::TexturePoll::Ready { texture }) =
                image.load_for_size(ui.ctx(), rect.size())
            {
                let scale = (rect.width() / texture.size.x).min(rect.height() / texture.size.y);
                image.paint_at(
                    ui,
                    Rect::from_center_size(rect.center(), texture.size * scale),
                );
            } else {
                image.max_size(rect.size()).paint_at(ui, rect);
            }
        } else if let Some(path) = video_path {
            let probe = video_info(ui.ctx(), &path);
            let size_bytes = file_size(ui.ctx(), &path);
            let footer_h = 44.0;
            let stage_rect = Rect::from_min_max(
                rect.min,
                egui::pos2(
                    rect.right(),
                    (rect.bottom() - footer_h).max(rect.top() + 80.0),
                ),
            );
            let key = crate::app::staged_video_key(target);
            let status = app.video.status(&key);
            let active = status.is_some();
            let playing = status
                .as_ref()
                .is_some_and(|st| st.state == crate::video::State::Playing);
            let muted = app.video.muted();
            let poster_tex = video_poster_texture(ui.ctx(), &path);

            let has_visual =
                status.as_ref().and_then(|st| st.frame.as_ref()).is_some() || poster_tex.is_some();

            if has_visual {
                let aspect = status
                    .as_ref()
                    .and_then(|st| st.frame.as_ref())
                    .map(|f| f.resolution_vec2())
                    .or_else(|| poster_tex.as_ref().map(|t| t.resolution_vec2()))
                    .unwrap_or(vec2(16.0, 9.0));
                let media_rect = super::conversation::fit_within(aspect, stage_rect);
                if active {
                    app.video.saw(&key);
                }
                ui.painter()
                    .rect_filled(media_rect, 8.0, egui::Color32::BLACK);
                if let Some(frame) = status.as_ref().and_then(|st| st.frame.as_ref()) {
                    super::conversation::paint_texture(
                        ui,
                        super::conversation::fit_within(frame.resolution_vec2(), media_rect),
                        frame.id(),
                        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        8.0,
                    );
                } else if let Some(poster) = &poster_tex {
                    super::conversation::paint_texture(
                        ui,
                        media_rect,
                        poster.id(),
                        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        8.0,
                    );
                }

                let response = ui
                    .interact(
                        media_rect,
                        ui.scope_id().with(("staged-video-stage", target)),
                        Sense::click(),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);

                if !playing {
                    ui.painter()
                        .rect_filled(media_rect, 8.0, egui::Color32::from_black_alpha(48));
                    let disc = Rect::from_center_size(media_rect.center(), Vec2::splat(52.0));
                    ui.painter().circle_filled(
                        disc.center(),
                        26.0,
                        egui::Color32::from_black_alpha(150),
                    );
                    theme::paint_icon(ui, Icon::Play, disc, 22.0, egui::Color32::WHITE);
                }

                if !active
                    && let Some(info) = probe.as_ref().and_then(Option::as_ref)
                    && info.seconds > 0
                {
                    let dur = crate::util::duration(info.seconds);
                    let galley = ui.painter().bidi_layout_no_wrap(
                        dur,
                        theme::medium(12.0),
                        egui::Color32::WHITE,
                    );
                    let pill = Rect::from_min_size(
                        egui::pos2(
                            media_rect.left() + 8.0,
                            media_rect.bottom() - galley.size().y - 12.0,
                        ),
                        galley.size() + vec2(12.0, 4.0),
                    );
                    ui.painter()
                        .rect_filled(pill, 4.0, egui::Color32::from_black_alpha(160));
                    ui.painter()
                        .galley(pill.min + vec2(6.0, 2.0), galley, egui::Color32::WHITE);
                }

                let mut controls_used = false;
                if let Some(st) = &status {
                    let mute_rect = Rect::from_min_size(
                        egui::pos2(media_rect.right() - 36.0, media_rect.top() + 8.0),
                        Vec2::splat(28.0),
                    );
                    let mute_response = ui
                        .interact(
                            mute_rect,
                            ui.scope_id().with(("staged-video-mute", target)),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .bidi_hover_text(if muted {
                            crate::i18n::gettext(app.locale, "Unmute")
                        } else {
                            crate::i18n::gettext(app.locale, "Mute")
                        });
                    ui.painter().circle_filled(
                        mute_rect.center(),
                        14.0,
                        egui::Color32::from_black_alpha(150),
                    );
                    theme::paint_icon(
                        ui,
                        if muted { Icon::VolumeX } else { Icon::Volume2 },
                        mute_rect,
                        15.0,
                        egui::Color32::WHITE,
                    );
                    if mute_response.clicked() {
                        controls_used = true;
                        video_action = Some(Action::ToggleVideoSound);
                    }

                    // Bottom seek bar for scrubbing forward/backward while active.
                    let bar_rect = Rect::from_min_max(
                        egui::pos2(
                            media_rect.left() + 8.0,
                            (media_rect.bottom() - 26.0).max(media_rect.top()),
                        ),
                        egui::pos2(media_rect.right() - 8.0, media_rect.bottom() - 6.0),
                    );
                    if bar_rect.width() >= 64.0 {
                        let seek_response = ui
                            .interact(
                                bar_rect,
                                ui.scope_id().with(("staged-video-seek", target)),
                                Sense::click_and_drag(),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let line = Rect::from_min_max(
                            egui::pos2(bar_rect.left() + 8.0, bar_rect.center().y - 1.5),
                            egui::pos2(bar_rect.right() - 8.0, bar_rect.center().y + 1.5),
                        );
                        let pointed = seek_response
                            .interact_pointer_pos()
                            .filter(|_| line.width() > 0.0)
                            .map(|p| ((p.x - line.left()) / line.width()).clamp(0.0, 1.0));
                        let fraction = if seek_response.dragged() {
                            pointed.unwrap_or_else(|| st.fraction())
                        } else {
                            st.fraction()
                        };
                        ui.painter().rect_filled(
                            bar_rect,
                            5.0,
                            egui::Color32::from_black_alpha(150),
                        );
                        ui.painter()
                            .rect_filled(line, 1.5, egui::Color32::from_white_alpha(95));
                        let played =
                            egui::pos2(line.left() + fraction * line.width(), line.center().y);
                        ui.painter().rect_filled(
                            Rect::from_min_max(line.min, egui::pos2(played.x, line.bottom())),
                            1.5,
                            palette.accent,
                        );
                        ui.painter().circle_filled(played, 5.0, palette.accent);
                        if seek_response.clicked()
                            || seek_response.dragged()
                            || seek_response.drag_stopped()
                        {
                            controls_used = true;
                        }
                        if (seek_response.clicked() || seek_response.drag_stopped())
                            && let Some(fraction) = pointed
                        {
                            video_action = Some(Action::SeekVideo {
                                message: key.clone(),
                                fraction,
                            });
                        }
                    }
                }

                if !controls_used && response.clicked() {
                    video_action = Some(Action::PlayStagedVideo {
                        id: target,
                        path: path.clone(),
                    });
                }

                let footer_rect = Rect::from_min_max(
                    egui::pos2(rect.left(), stage_rect.bottom() + 6.0),
                    rect.max,
                );
                let mut footer = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(footer_rect)
                        .layout(Layout::top_down(Align::Center)),
                );
                let meta = match size_bytes {
                    Some(bytes) => format!("{name} · {}", crate::util::bytes(bytes)),
                    None => name,
                };
                crate::bidi::label(
                    &mut footer,
                    egui::RichText::new(meta)
                        .size(12.5)
                        .color(palette.secondary),
                );
            } else if probe.is_none() {
                theme::paint_spinner(ui, stage_rect, 24.0, palette.secondary);
            } else {
                let mut body = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(rect)
                        .layout(Layout::top_down(Align::Center)),
                );
                body.add_space((rect.height() / 2.0 - 75.0).max(0.0));
                let (icon, _) = body.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
                theme::paint_icon(&body, Icon::Video, icon, 54.0, palette.secondary);
                body.add(crate::bidi::label_widget(
                    &body,
                    egui::RichText::new(name).color(palette.text),
                    egui::TextWrapMode::Wrap,
                ));
                if let Some(size) = size_bytes {
                    crate::bidi::label(
                        &mut body,
                        egui::RichText::new(crate::util::bytes(size)).color(palette.secondary),
                    );
                }
                crate::bidi::label(
                    &mut body,
                    egui::RichText::new(crate::i18n::gettext(
                        app.locale,
                        "Preview unavailable — will still send normally",
                    ))
                    .size(12.0)
                    .color(palette.secondary),
                );
            }
        } else if matches!(item.item, Pending::Picture { .. }) {
            theme::paint_spinner(ui, rect, 24.0, palette.secondary);
        } else {
            let mut body = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(Layout::top_down(Align::Center)),
            );
            body.add_space((rect.height() / 2.0 - 65.0).max(0.0));
            let (icon, _) = body.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
            theme::paint_icon(&body, Icon::FileText, icon, 54.0, palette.secondary);
            body.add(crate::bidi::label_widget(
                &body,
                egui::RichText::new(name).color(palette.text),
                egui::TextWrapMode::Wrap,
            ));
            let size = match &item.item {
                Pending::Picture { .. } => None,
                Pending::File(path) | Pending::Document(path) => file_size(ui.ctx(), path),
            };
            if let Some(size) = size {
                crate::bidi::label(
                    &mut body,
                    egui::RichText::new(crate::util::bytes(size)).color(palette.secondary),
                );
            }
        }
    }
    if let Some(action) = video_action {
        app.actions.push(action);
    }
    if edit {
        app.actions.push(Action::EditPicture(target));
    }
    if close {
        app.actions.push(Action::ClearPending);
    }
}

/// File inspection happens off the UI thread; only the selected file's answer is retained.
#[derive(Clone)]
struct FileSize {
    path: std::path::PathBuf,
    size: std::sync::Arc<std::sync::OnceLock<Option<u64>>>,
}

fn file_size(ctx: &egui::Context, path: &std::path::Path) -> Option<u64> {
    let key = egui::Id::unique("attachment-review-file-size");
    let current = ctx.data(|data| data.get_temp::<FileSize>(key));
    if let Some(current) = current.filter(|current| current.path == path) {
        return current.size.get().copied().flatten();
    }
    let size = std::sync::Arc::new(std::sync::OnceLock::new());
    ctx.data_mut(|data| {
        data.insert_temp(
            key,
            FileSize {
                path: path.to_owned(),
                size: size.clone(),
            },
        )
    });
    let path = path.to_owned();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("attachment-info".into())
        .spawn(move || {
            let _ = size.set(std::fs::metadata(path).ok().map(|info| info.len()));
            ctx.request_repaint();
        });
    None
}

/// Decoded poster frame and duration of a staged MP4 video.
#[derive(Clone)]
struct StagedVideoInfo {
    picture: Option<std::sync::Arc<egui::ColorImage>>,
    seconds: u32,
}

#[derive(Clone)]
struct VideoProbe {
    result: std::sync::Arc<std::sync::OnceLock<Option<StagedVideoInfo>>>,
}

/// Probes a staged MP4 off the UI thread; returns `None` while still reading,
/// `Some(None)` if decoding failed, or `Some(Some(info))` on success.
fn video_info(ctx: &egui::Context, path: &std::path::Path) -> Option<Option<StagedVideoInfo>> {
    let key = egui::Id::unique(("attachment-video-probe", path));
    if let Some(probe) = ctx.data(|data| data.get_temp::<VideoProbe>(key)) {
        return probe.result.get().cloned();
    }
    let result = std::sync::Arc::new(std::sync::OnceLock::new());
    ctx.data_mut(|data| {
        data.insert_temp(
            key,
            VideoProbe {
                result: result.clone(),
            },
        )
    });
    let path = path.to_owned();
    let ctx = ctx.clone();
    let _ = std::thread::Builder::new()
        .name("attachment-video-probe".into())
        .spawn(move || {
            let parsed = std::fs::read(&path).ok().and_then(|bytes| {
                let poster = crate::animation::poster(&bytes)?;
                let picture = poster.picture.map(|rgb| {
                    let size = [rgb.width() as usize, rgb.height() as usize];
                    std::sync::Arc::new(egui::ColorImage::from_rgb(size, rgb.as_raw()))
                });
                Some(StagedVideoInfo {
                    picture,
                    seconds: poster.seconds,
                })
            });
            let _ = result.set(parsed);
            ctx.request_repaint();
        });
    None
}

/// Uploads and caches the poster texture for a staged MP4 video once ready.
fn video_poster_texture(
    ctx: &egui::Context,
    path: &std::path::Path,
) -> Option<egui::TextureHandle> {
    let tex_key = egui::Id::unique(("attachment-video-poster", path));
    if let Some(handle) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(tex_key)) {
        return Some(handle);
    }
    let info = video_info(ctx, path)??;
    let image = info.picture?;
    let handle = ctx.load_texture(
        format!("staged-video-poster-{}", path.display()),
        image,
        egui::TextureOptions::LINEAR,
    );
    ctx.data_mut(|data| data.insert_temp(tex_key, handle.clone()));
    Some(handle)
}
