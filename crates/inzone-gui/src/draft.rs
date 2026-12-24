//! The changes made to one profile that are not on the mouse yet, and the way
//! back through them. Knows neither the window nor the mouse.

use inzone_core::profile::ProfileSettings;

const MAX_UNDO_STEPS: usize = 64;

/// A profile's name and whether it is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileMeta {
    pub name: String,
    pub enabled: bool,
}

impl ProfileMeta {
    /// See [`ProfileSettings::rebase`].
    fn rebase(&self, edited: &Self, fresh: &Self) -> Self {
        Self {
            name: if self.name == edited.name {
                fresh.name.clone()
            } else {
                edited.name.clone()
            },
            enabled: if self.enabled == edited.enabled {
                fresh.enabled
            } else {
                edited.enabled
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Edit<T> {
    /// What the mouse held when the change was made on top of it.
    base: T,
    edited: T,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct State {
    settings: Option<Edit<ProfileSettings>>,
    meta: Option<Edit<ProfileMeta>>,
}

impl State {
    fn rebase(&mut self, settings: &ProfileSettings, meta: Option<&ProfileMeta>) {
        self.settings = self
            .settings
            .take()
            .map(|e| Edit {
                base: *settings,
                edited: e.base.rebase(&e.edited, settings),
            })
            .filter(|e| e.edited != e.base);
        if let Some(meta) = meta {
            self.meta = self
                .meta
                .take()
                .map(|e| Edit {
                    base: meta.clone(),
                    edited: e.base.rebase(&e.edited, meta),
                })
                .filter(|e| e.edited != e.base);
        }
    }
}

#[derive(Debug, Default)]
pub struct ProfileDraft {
    now: State,
    /// Oldest first.
    undo: Vec<State>,
    /// The one to return to first is last.
    redo: Vec<State>,
}

impl ProfileDraft {
    pub fn settings(&self) -> Option<ProfileSettings> {
        self.now.settings.as_ref().map(|e| e.edited)
    }

    pub fn meta(&self) -> Option<&ProfileMeta> {
        self.now.meta.as_ref().map(|e| &e.edited)
    }

    pub fn is_dirty(&self) -> bool {
        self.now != State::default()
    }

    /// Changes the settings; `base` is what the mouse holds. Returns whether
    /// that made a difference.
    pub fn edit_settings(
        &mut self,
        base: ProfileSettings,
        f: impl FnOnce(&mut ProfileSettings),
    ) -> bool {
        let mut edit = self
            .now
            .settings
            .clone()
            .unwrap_or(Edit { base, edited: base });
        f(&mut edit.edited);
        self.advance(State {
            settings: (edit.edited != edit.base).then_some(edit),
            meta: self.now.meta.clone(),
        })
    }

    /// Like [`edit_settings`](Self::edit_settings), for the name and flag.
    pub fn edit_meta(&mut self, base: ProfileMeta, f: impl FnOnce(&mut ProfileMeta)) -> bool {
        let mut edit = self.now.meta.clone().unwrap_or_else(|| Edit {
            base: base.clone(),
            edited: base,
        });
        f(&mut edit.edited);
        self.advance(State {
            settings: self.now.settings.clone(),
            meta: (edit.edited != edit.base).then_some(edit),
        })
    }

    fn advance(&mut self, next: State) -> bool {
        if next == self.now {
            return false;
        }
        if self.undo.len() >= MAX_UNDO_STEPS {
            self.undo.remove(0);
        }
        self.undo.push(std::mem::replace(&mut self.now, next));
        self.redo.clear();
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns whether there was a step to go back to.
    pub fn undo(&mut self) -> bool {
        let Some(state) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, state));
        true
    }

    /// Returns whether there was a step to go forward to.
    pub fn redo(&mut self) -> bool {
        let Some(state) = self.redo.pop() else {
            return false;
        };
        self.undo.push(std::mem::replace(&mut self.now, state));
        true
    }

    /// Carries the changes over to a newer read of the profile. The history
    /// moves along, or going back would also bring back values that changed on
    /// the mouse meanwhile.
    pub fn rebase(&mut self, settings: &ProfileSettings, meta: Option<&ProfileMeta>) {
        self.now.rebase(settings, meta);
        for steps in [&mut self.undo, &mut self.redo] {
            steps.iter_mut().for_each(|s| s.rebase(settings, meta));
            // Steps that the new read made equal would look like dead keys.
            steps.dedup();
            while steps.last() == Some(&self.now) {
                steps.pop();
            }
        }
    }

    /// Notes what a write put on the mouse. Changes made while it was on its
    /// way stay; the history from before it goes.
    pub fn applied(&mut self, settings: Option<ProfileSettings>, meta: Option<ProfileMeta>) {
        if let (Some(edit), Some(settings)) = (&mut self.now.settings, settings) {
            edit.base = settings;
        }
        if let (Some(edit), Some(meta)) = (&mut self.now.meta, meta) {
            edit.base = meta;
        }
        self.undo.clear();
        self.redo.clear();
    }

    pub fn discard(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::read::{ButtonMode, KeyAction, Led, ProfileFunction};
    use inzone_core::settings::{Dpi, LiftOff, PollingRate};

    use super::*;

    fn on_mouse() -> ProfileSettings {
        ProfileSettings {
            function: ProfileFunction {
                polling_rate: PollingRate::Hz1000,
                angle_snap: false,
                lift_off: LiftOff::Short,
                dpi: dpi(800),
                motion_sync: true,
                led: Led {
                    brightness: 100,
                    red: 0xff,
                    green: 0xff,
                    blue: 0xff,
                },
            },
            modes: [ButtonMode::Default; 5],
            targets: [KeyAction::None; 5],
        }
    }

    fn dpi(value: u32) -> Dpi {
        Dpi::new(value).unwrap()
    }

    fn meta(name: &str) -> ProfileMeta {
        ProfileMeta {
            name: name.to_owned(),
            enabled: true,
        }
    }

    #[test]
    fn undo_after_a_new_read_keeps_what_changed_on_the_mouse() {
        let mut draft = ProfileDraft::default();
        draft.edit_settings(on_mouse(), |s| s.function.dpi = dpi(1600));
        draft.edit_settings(on_mouse(), |s| s.function.dpi = dpi(3200));

        let mut fresh = on_mouse();
        fresh.function.led.green = 0;
        draft.rebase(&fresh, None);
        assert!(draft.undo());
        let mut expected = fresh;
        expected.function.dpi = dpi(1600);
        assert_eq!(draft.settings(), Some(expected));

        // The same for the way forward.
        fresh.function.angle_snap = true;
        draft.rebase(&fresh, None);
        assert!(draft.redo());
        let mut expected = fresh;
        expected.function.dpi = dpi(3200);
        assert_eq!(draft.settings(), Some(expected));
    }

    #[test]
    fn what_was_typed_during_a_write_stays_a_change() {
        let mut draft = ProfileDraft::default();
        draft.edit_meta(meta("Old"), |m| m.name = "Are".to_owned());
        draft.edit_meta(meta("Old"), |m| m.name = "Arena".to_owned());
        draft.applied(None, Some(meta("Are")));
        draft.rebase(&on_mouse(), Some(&meta("Are")));
        assert_eq!(draft.meta(), Some(&meta("Arena")));

        draft.applied(None, Some(meta("Arena")));
        draft.rebase(&on_mouse(), Some(&meta("Arena")));
        assert!(!draft.is_dirty());
    }

    #[test]
    fn steps_that_a_new_read_makes_equal_are_dropped() {
        let mut draft = ProfileDraft::default();
        draft.edit_settings(on_mouse(), |s| s.function.dpi = dpi(1600));
        draft.edit_settings(on_mouse(), |s| s.function.motion_sync = false);

        let mut fresh = on_mouse();
        fresh.function.dpi = dpi(1600);
        draft.rebase(&fresh, None);
        assert!(draft.undo());
        assert!(!draft.is_dirty());
        assert!(!draft.can_undo());
    }

    #[test]
    fn a_new_read_keeps_the_name_and_takes_the_flag() {
        let mut draft = ProfileDraft::default();
        draft.edit_meta(meta("Old"), |m| m.name = "Mine".to_owned());
        let fresh = ProfileMeta {
            enabled: false,
            ..meta("Theirs")
        };
        draft.rebase(&on_mouse(), Some(&fresh));
        assert_eq!(
            draft.meta(),
            Some(&ProfileMeta {
                name: "Mine".to_owned(),
                enabled: false
            })
        );
    }
}
