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

/// A control that changes a value many times on the way to the one wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Name,
    Dpi,
    Brightness,
    LedColour,
}

#[derive(Debug, Default)]
pub struct ProfileDraft {
    now: State,
    /// Oldest first.
    undo: Vec<State>,
    /// The one to return to first is last.
    redo: Vec<State>,
    /// The control whose changes the last undo step is still taking in.
    run: Option<Control>,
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
    ///
    /// Changes that come one after another from the same `control` are one
    /// step to undo, until [`end_run`](Self::end_run).
    pub fn edit_settings(
        &mut self,
        base: ProfileSettings,
        control: Option<Control>,
        f: impl FnOnce(&mut ProfileSettings),
    ) -> bool {
        let mut edit = self
            .now
            .settings
            .clone()
            .unwrap_or(Edit { base, edited: base });
        f(&mut edit.edited);
        let next = State {
            settings: (edit.edited != edit.base).then_some(edit),
            meta: self.now.meta.clone(),
        };
        self.advance(next, control)
    }

    /// Like [`edit_settings`](Self::edit_settings), for the name and flag.
    pub fn edit_meta(
        &mut self,
        base: ProfileMeta,
        control: Option<Control>,
        f: impl FnOnce(&mut ProfileMeta),
    ) -> bool {
        let mut edit = self.now.meta.clone().unwrap_or_else(|| Edit {
            base: base.clone(),
            edited: base,
        });
        f(&mut edit.edited);
        let next = State {
            settings: self.now.settings.clone(),
            meta: (edit.edited != edit.base).then_some(edit),
        };
        self.advance(next, control)
    }

    fn advance(&mut self, next: State, control: Option<Control>) -> bool {
        if next == self.now {
            return false;
        }
        let before = std::mem::replace(&mut self.now, next);
        self.redo.clear();
        if control.is_none() || control != self.run {
            if self.undo.len() >= MAX_UNDO_STEPS {
                self.undo.remove(0);
            }
            self.undo.push(before);
        }
        self.run = control;
        // Back where the run began: there is nothing to undo.
        if self.undo.last() == Some(&self.now) {
            self.undo.pop();
            self.run = None;
        }
        true
    }

    /// The control was let go: its next change is a new step.
    pub fn end_run(&mut self) {
        self.run = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Returns whether there was a step to go back to.
    pub fn undo(&mut self) -> bool {
        self.end_run();
        let Some(state) = self.undo.pop() else {
            return false;
        };
        self.redo.push(std::mem::replace(&mut self.now, state));
        true
    }

    /// Returns whether there was a step to go forward to.
    pub fn redo(&mut self) -> bool {
        self.end_run();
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
        self.end_run();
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
        self.end_run();
    }

    pub fn discard(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use inzone_core::profile::ButtonChoice;
    use inzone_core::read::{ButtonMode, KeyAction, Led, ProfileFunction};
    use inzone_core::settings::{Dpi, LiftOff, PollingRate};
    use proptest::prelude::*;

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
        draft.edit_settings(on_mouse(), None, |s| s.function.dpi = dpi(1600));
        draft.edit_settings(on_mouse(), None, |s| s.function.dpi = dpi(3200));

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
        draft.edit_meta(meta("Old"), None, |m| m.name = "Are".to_owned());
        draft.edit_meta(meta("Old"), None, |m| m.name = "Arena".to_owned());
        draft.applied(None, Some(meta("Are")));
        draft.rebase(&on_mouse(), Some(&meta("Are")));
        assert_eq!(draft.meta(), Some(&meta("Arena")));

        draft.applied(None, Some(meta("Arena")));
        draft.rebase(&on_mouse(), Some(&meta("Arena")));
        assert!(!draft.is_dirty());
    }

    #[test]
    fn a_drag_is_one_step() {
        let mut draft = ProfileDraft::default();
        let mut drag = |to: &[u32]| {
            for &value in to {
                draft.edit_settings(on_mouse(), Some(Control::Dpi), |s| {
                    s.function.dpi = dpi(value)
                });
            }
            draft.end_run();
        };
        drag(&[850, 900, 950]);
        drag(&[1000, 1050]);
        draft.edit_settings(on_mouse(), Some(Control::Brightness), |s| {
            s.function.led.brightness = 40
        });

        let shown = |draft: &ProfileDraft| {
            let f = draft.settings().unwrap_or(on_mouse()).function;
            (f.dpi.get(), f.led.brightness)
        };
        assert!(draft.undo());
        assert_eq!(shown(&draft), (1050, 100));
        assert!(draft.undo());
        assert_eq!(shown(&draft), (950, 100));
        assert!(draft.undo());
        assert_eq!(shown(&draft), (800, 100));
        assert!(!draft.can_undo());

        for value in [850, 800] {
            draft.edit_settings(on_mouse(), Some(Control::Dpi), |s| {
                s.function.dpi = dpi(value)
            });
        }
        assert!(!draft.can_undo());
    }

    #[test]
    fn steps_that_a_new_read_makes_equal_are_dropped() {
        let mut draft = ProfileDraft::default();
        draft.edit_settings(on_mouse(), None, |s| s.function.dpi = dpi(1600));
        draft.edit_settings(on_mouse(), None, |s| s.function.motion_sync = false);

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
        draft.edit_meta(meta("Old"), None, |m| m.name = "Mine".to_owned());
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

    /// Any settings the mouse may hold. Often two of them share a value.
    fn any_settings() -> impl Strategy<Value = ProfileSettings> {
        let function = (
            prop::sample::select(PollingRate::ALL.to_vec()),
            any::<bool>(),
            prop::sample::select(vec![LiftOff::Short, LiftOff::Middle, LiftOff::Long]),
            prop::sample::select(vec![100, 800, 1600, 30000]),
            any::<bool>(),
            (0..=2u8, 0..=2u8, 0..=2u8, 0..=2u8),
        )
            .prop_map(
                |(polling_rate, angle_snap, lift_off, dpi, motion_sync, led)| {
                    let (brightness, red, green, blue) = led;
                    ProfileFunction {
                        polling_rate,
                        angle_snap,
                        lift_off,
                        dpi: Dpi::new(dpi).unwrap(),
                        motion_sync,
                        led: Led {
                            brightness,
                            red,
                            green,
                            blue,
                        },
                    }
                },
            );
        let choice = prop_oneof![
            Just(ButtonChoice::Default),
            Just(ButtonChoice::Off),
            (1..=5u8).prop_map(|b| ButtonChoice::Remap(KeyAction::Mouse(b))),
        ];
        (function, prop::collection::vec(choice, 5)).prop_map(|(function, choices)| {
            let mut settings = ProfileSettings {
                function,
                modes: [ButtonMode::Default; 5],
                targets: [KeyAction::None; 5],
            };
            for (i, choice) in choices.into_iter().enumerate() {
                settings.set_button(i, choice);
            }
            settings
        })
    }

    /// Every setting that can be changed on its own.
    fn each(s: &ProfileSettings) -> Vec<String> {
        let f = &s.function;
        let mut all = vec![
            format!("{:?}", f.dpi),
            format!("{:?}", f.polling_rate),
            format!("{:?}", f.lift_off),
            format!("motion sync {}", f.motion_sync),
            format!("angle snap {}", f.angle_snap),
            format!("{:?}", f.led),
        ];
        all.extend((0..5).map(|i| format!("{:?}", s.button(i))));
        all
    }

    type Profile = (ProfileSettings, ProfileMeta);

    fn any_profile() -> impl Strategy<Value = Profile> {
        (any_settings(), "[ab]?", any::<bool>())
            .prop_map(|(settings, name, enabled)| (settings, ProfileMeta { name, enabled }))
    }

    /// [`each`], then the name and the flag.
    fn each_of((settings, meta): &Profile) -> Vec<String> {
        let mut all = each(settings);
        all.push(format!("name {}", meta.name));
        all.push(format!("enabled {}", meta.enabled));
        all
    }

    const NAME: usize = 11;
    const ENABLED: usize = 12;

    #[derive(Debug, Clone)]
    enum Step {
        /// Gives one entry of [`each_of`] the value it has in this profile, as
        /// a click or as part of a drag.
        Edit(usize, Profile, bool),
        LetGo,
        Undo,
        Redo,
        /// The mouse is read again and holds this now.
        Read(Profile),
        /// Everything is written to the mouse, and read again.
        Write,
    }

    fn any_step() -> impl Strategy<Value = Step> {
        prop_oneof![
            8 => (0..=ENABLED, any_profile(), any::<bool>())
                .prop_map(|(i, to, drag)| Step::Edit(i, to, drag)),
            1 => Just(Step::LetGo),
            4 => Just(Step::Undo),
            3 => Just(Step::Redo),
            2 => any_profile().prop_map(Step::Read),
            1 => Just(Step::Write),
        ]
    }

    fn edit(draft: &mut ProfileDraft, held: &Profile, i: usize, to: &Profile, drag: bool) -> bool {
        let control = match i {
            0 => Some(Control::Dpi),
            5 => Some(Control::LedColour),
            NAME => Some(Control::Name),
            _ => None,
        }
        .filter(|_| drag);
        if i >= NAME {
            return draft.edit_meta(held.1.clone(), control, |m| match i {
                NAME => m.name.clone_from(&to.1.name),
                _ => m.enabled = to.1.enabled,
            });
        }
        draft.edit_settings(held.0, control, |s| {
            let (f, to_f) = (&mut s.function, &to.0.function);
            match i {
                0 => f.dpi = to_f.dpi,
                1 => f.polling_rate = to_f.polling_rate,
                2 => f.lift_off = to_f.lift_off,
                3 => f.motion_sync = to_f.motion_sync,
                4 => f.angle_snap = to_f.angle_snap,
                5 => f.led = to_f.led,
                _ => s.set_button(i - 6, to.0.button(i - 6)),
            }
        })
    }

    /// What the window shows: the draft where there is one, else the mouse.
    fn shown(draft: &ProfileDraft, held: &Profile) -> Profile {
        (
            draft.settings().unwrap_or(held.0),
            draft.meta().unwrap_or(&held.1).clone(),
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(500))]

        /// Any run of changes, undos, redos, reads and writes, then a discard.
        #[test]
        fn a_draft_never_loses_or_invents_a_change(
            mut held in any_profile(),
            steps in prop::collection::vec(any_step(), 1..40),
        ) {
            let mut draft = ProfileDraft::default();
            // The values given to each entry so far.
            let mut given = vec![Vec::new(); ENABLED + 1];
            for step in steps {
                let before = each_of(&shown(&draft, &held));
                match &step {
                    Step::Edit(i, to, drag) => {
                        let changed = edit(&mut draft, &held, *i, to, *drag);
                        let mut expected = before.clone();
                        expected[*i] = each_of(to).swap_remove(*i);
                        given[*i].push(expected[*i].clone());
                        prop_assert_eq!(changed, expected != before);
                        prop_assert_eq!(each_of(&shown(&draft, &held)), expected);
                    }
                    Step::LetGo => draft.end_run(),
                    Step::Undo | Step::Redo => {
                        let undo = matches!(step, Step::Undo);
                        let go = |draft: &mut ProfileDraft, undo| {
                            if undo { draft.undo() } else { draft.redo() }
                        };
                        let can = if undo { draft.can_undo() } else { draft.can_redo() };
                        prop_assert_eq!(go(&mut draft, undo), can);
                        let after = each_of(&shown(&draft, &held));
                        // A step always does something, and can be taken back.
                        prop_assert_eq!(after != before, can);
                        if can {
                            prop_assert!(go(&mut draft, !undo));
                            prop_assert_eq!(each_of(&shown(&draft, &held)), before);
                            prop_assert!(go(&mut draft, undo));
                            prop_assert_eq!(each_of(&shown(&draft, &held)), after);
                        }
                    }
                    Step::Read(fresh) => {
                        let old = each_of(&held);
                        held = fresh.clone();
                        draft.rebase(&held.0, Some(&held.1));
                        let fresh = each_of(&held);
                        for (i, now) in each_of(&shown(&draft, &held)).iter().enumerate() {
                            let touched = before[i] != old[i];
                            prop_assert_eq!(now, if touched { &before[i] } else { &fresh[i] });
                        }
                    }
                    Step::Write => {
                        held = shown(&draft, &held);
                        draft.applied(Some(held.0), Some(held.1.clone()));
                        draft.rebase(&held.0, Some(&held.1));
                        prop_assert!(!draft.is_dirty() && !draft.can_undo() && !draft.can_redo());
                        given.iter_mut().for_each(Vec::clear);
                    }
                }
                let (now, held) = (each_of(&shown(&draft, &held)), each_of(&held));
                prop_assert_eq!(draft.is_dirty(), now != held);
                for (i, value) in now.iter().enumerate() {
                    prop_assert!(*value == held[i] || given[i].contains(value), "{}", value);
                }
            }
            // All the way back, there is no change left.
            while draft.undo() {}
            prop_assert!(!draft.is_dirty());
            draft.redo();
            draft.discard();
            prop_assert!(!draft.is_dirty() && !draft.can_undo() && !draft.can_redo());
        }
    }
}
