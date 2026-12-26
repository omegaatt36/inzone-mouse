//! The page that lists backups and says what restoring each would change.
//!
//! It only reads. Restoring is a write like any other, so the page asks the
//! settings view for it.

use std::path::PathBuf;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::live_region::LiveRegion;
use gpui_kit::component::Disableable as _;
use gpui_kit::{
    div, prelude::*, px, AnyElement, Context, Div, EventEmitter, SharedString, Task,
    TestSupportExt as _, Window,
};
use inzone_backup::{Kept, Listing, Store};
use inzone_core::backup::Backup;
use inzone_core::settings::ProfileSlot;

use crate::device::DeviceHandle;
use crate::model::{self, Change};
use crate::theme;
use crate::view::{heading, hint};

/// How many of the newest are shown. The rest stay in the folder.
const SHOWN: usize = 50;

pub enum BackupsEvent {
    Restore(Box<Kept>),
    Close,
}

struct Row {
    kept: Kept,
    /// What restoring it would change. `None` if the mouse could not be read.
    changes: Option<Vec<(Option<ProfileSlot>, Vec<Change>)>>,
}

pub struct BackupsPage {
    device: DeviceHandle,
    store: Store,
    rows: Vec<Row>,
    older: usize,
    unreadable: Vec<(PathBuf, String)>,
    error: Option<String>,
    busy: bool,
    _job: Option<Task<()>>,
}

impl EventEmitter<BackupsEvent> for BackupsPage {}

/// What one look at the folder and the mouse gave.
struct Found {
    listing: Result<Listing, String>,
    now: Result<Backup, String>,
    /// Why a backup that was just made is no way back.
    warning: Option<String>,
}

fn look(device: &DeviceHandle, store: &Store, keep: bool) -> Found {
    let mut now = device
        .read(|d| Ok(d.back_up()?))
        .map_err(|err| format!("{err:#}"));
    let mut warning = None;
    if keep {
        warning = now
            .as_ref()
            .ok()
            .and_then(|now| now.check_restorable().err())
            .map(|err| format!("This backup cannot be restored: {err}"));
        now = now.and_then(|backup| match store.keep(&backup) {
            Ok(_) => Ok(backup),
            Err(err) => Err(err.to_string()),
        });
    }
    Found {
        listing: store.list().map_err(|err| err.to_string()),
        now,
        warning,
    }
}

impl BackupsPage {
    pub fn new(device: DeviceHandle, store: Store, cx: &mut Context<Self>) -> Self {
        let mut page = Self {
            device,
            store,
            rows: Vec::new(),
            older: 0,
            unreadable: Vec::new(),
            error: None,
            busy: false,
            _job: None,
        };
        page.reload(false, cx);
        page
    }

    /// Reads the folder and the mouse again, first keeping a backup if `keep`.
    pub fn reload(&mut self, keep: bool, cx: &mut Context<Self>) {
        let (device, store) = (self.device.clone(), self.store.clone());
        let found = cx.background_spawn(async move { look(&device, &store, keep) });
        self.busy = true;
        self._job = Some(cx.spawn(async move |this, cx| {
            let found = found.await;
            let _ = this.update(cx, |page, cx| {
                page.busy = false;
                page.show(found);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn show(&mut self, found: Found) {
        let (now, mouse_error) = match found.now {
            Ok(now) => (Some(now), None),
            Err(err) => (None, Some(err)),
        };
        let (listing, folder_error) = match found.listing {
            Ok(listing) => (listing, None),
            Err(err) => (Listing::default(), Some(err)),
        };
        self.error = folder_error.or(mouse_error).or(found.warning);
        self.older = listing.kept.len().saturating_sub(SHOWN);
        self.unreadable = listing.unreadable;
        self.rows = listing
            .kept
            .into_iter()
            .take(SHOWN)
            .map(|kept| Row {
                changes: now
                    .as_ref()
                    .map(|now| model::backup_changes(now, &kept.backup)),
                kept,
            })
            .collect();
    }

    #[cfg(test)]
    pub fn changes_per_row(&self) -> Vec<Option<usize>> {
        let count = |row: &Row| Some(row.changes.as_ref()?.iter().map(|(_, c)| c.len()).sum());
        self.rows.iter().map(count).collect()
    }

    fn render_row(&self, i: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement {
        let c = *theme::roles(cx);
        let changes: AnyElement = match &row.changes {
            None => hint("Cannot compare it with the mouse now.", &c).into_any_element(),
            Some(changes) if changes.is_empty() => hint(
                "The mouse has this saved. Restoring it only undoes changes that were not saved.",
                &c,
            )
            .into_any_element(),
            Some(changes) => div()
                .flex()
                .flex_col()
                .gap_1()
                .children(changes.iter().map(|(slot, changes)| {
                    let whose = slot.map(|slot| format!("Profile {}:", slot.get()));
                    div()
                        .text_xs()
                        .flex()
                        .flex_wrap()
                        .gap_x_3()
                        .children(whose)
                        .children(changes.iter().map(|ch| {
                            div()
                                .flex()
                                .gap_1p5()
                                .child(div().text_color(c.muted).child(ch.what))
                                .child(ch.from.clone())
                                .child(div().text_color(c.muted).child("→"))
                                .child(div().text_color(c.pending_text).child(ch.to.clone()))
                        }))
                }))
                .into_any_element(),
        };
        let made = row.kept.label();
        let act = if self.device.writes_allowed() {
            "Restore"
        } else {
            "Preview bytes"
        };
        let kept = row.kept.clone();
        div()
            .py_3()
            .flex()
            .items_start()
            .justify_between()
            .gap_6()
            .border_b_1()
            .border_color(c.line)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(made.clone())
                    .child(changes),
            )
            .child(
                Button::new(("restore", i))
                    .label(act)
                    .accessibility_label(format!("{act}: backup of {made}"))
                    .disabled(self.busy)
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(BackupsEvent::Restore(Box::new(kept.clone())));
                    })),
            )
    }
}

impl Render for BackupsPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = *theme::roles(cx);
        let about = format!(
            "The settings, names and switches of all four profiles are kept here before \
             anything is sent to the mouse. This app never deletes any. Folder: {}",
            self.store.dir().display()
        );
        let top = div()
            .flex()
            .items_start()
            .justify_between()
            .gap_6()
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(heading("backups-title", 2, "Backups"))
                    .child(hint(about, &c)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap_2()
                    .child(
                        Button::new("back-up-now")
                            .label("Back up now")
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.reload(true, cx))),
                    )
                    .child(
                        Button::new("backups-close")
                            .primary()
                            .label("Done")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(BackupsEvent::Close))),
                    ),
            );
        let note = |text: String| hint(text, &c).py_2();
        let empty = (self.rows.is_empty() && !self.busy).then(|| {
            div()
                .py_6()
                .text_color(c.muted)
                .child("No backups yet. The first one is made when you first apply a change.")
        });
        let older = (self.older > 0).then(|| note(format!("{} older in the folder.", self.older)));
        let unreadable = self.unreadable.iter().map(|(path, why)| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            note(format!("Cannot read {name}: {why}"))
        });
        let error = self.error.clone().map(|err| -> Div {
            div().child(
                LiveRegion::new("backups-error", SharedString::from(err))
                    .assertive()
                    .text_color(c.warning),
            )
        });
        div()
            .id("backups")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .max_w(px(900.))
                    .w_full()
                    .mx_auto()
                    .p_6()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(top)
                    .children(error)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .children(empty)
                            .children(
                                self.rows
                                    .iter()
                                    .enumerate()
                                    .map(|(i, row)| self.render_row(i, row, cx)),
                            )
                            .children(older)
                            .children(unreadable),
                    ),
            )
            .test_support()
    }
}
