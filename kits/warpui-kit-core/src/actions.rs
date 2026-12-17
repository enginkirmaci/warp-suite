//! The action table: one verb, described once, drawn by every surface.
//!
//! A host declares its verbs as [`ActionSpec`] values (on its own enum's
//! `spec()`), and the row a pointer hovers, the menu a right-click opens, the
//! palette row and the shortcut sheet all read the same description: the
//! label, the effect sentence a tooltip prints, the icon, the chord the app
//! actually answers and how the verb treats what it changes. A surface never
//! invents a label, a key or a confirmation rule of its own.

use crate::controls;
use crate::palette;
use gpui::{AnyElement, App, ClickEvent, ElementId, SharedString, Window};

/// What a verb does to the state it changes, as far as a surface needs to
/// know to keep the person safe. Surfaces read this instead of re-deciding
/// per row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reversibility {
    /// Nothing is lost: open, copy, select, or a toggle that undoes itself.
    /// The surface runs it and asks nothing.
    Safe,
    /// Reversible after the fact: the surface runs it in one step and offers
    /// Undo afterwards. Capturing what the undo needs is the surface's job.
    Undoable,
    /// Cannot be reversed: the surface asks a second time before running.
    Irreversible,
}

impl Reversibility {
    /// Whether the surface has to ask twice before the verb runs.
    pub fn asks_twice(self) -> bool {
        matches!(self, Self::Irreversible)
    }

    /// Whether the surface offers an Undo after the verb ran.
    pub fn offers_undo(self) -> bool {
        matches!(self, Self::Undoable)
    }
}

/// The row's weight inside a list: destructive rows wear the danger ink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Destructive,
}

/// One verb, described once: hover strip, context menu, palette and shortcut
/// sheet all read this description.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    /// Stable selector stem; a surface may decorate it with its own prefix.
    pub id: &'static str,
    /// The short imperative label ("Stage all").
    pub label: SharedString,
    /// What the verb does to this object, with its live count ("Stage all 3
    /// files in src/"). Empty reads as [`ActionSpec::label`].
    pub effect: SharedString,
    /// Optional leading glyph, a path the host's asset source serves.
    pub icon: Option<&'static str>,
    /// The chord the app actually answers; `None` prints no keycap. A surface
    /// never invents a key the window does not handle.
    pub keys: Option<SharedString>,
    /// Whether this object's state allows the verb right now.
    pub enabled: bool,
    /// The row's weight (plain or danger ink).
    pub tone: Tone,
    /// How the verb treats what it changes.
    pub reversibility: Reversibility,
}

impl ActionSpec {
    /// A plain, enabled verb with the effect defaulting to its label.
    pub fn new(id: &'static str, label: impl Into<SharedString>) -> Self {
        Self {
            id,
            label: label.into(),
            effect: SharedString::default(),
            icon: None,
            keys: None,
            enabled: true,
            tone: Tone::Plain,
            reversibility: Reversibility::Safe,
        }
    }

    /// The effect sentence a tooltip, menu hint or accessibility name prints.
    pub fn effect(mut self, effect: impl Into<SharedString>) -> Self {
        self.effect = effect.into();
        self
    }

    /// The leading glyph, a path the host's asset source serves.
    pub fn icon(mut self, icon: &'static str) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The chord the app answers; a row without a real binding passes none.
    pub fn keys(mut self, keys: impl Into<SharedString>) -> Self {
        self.keys = Some(keys.into());
        self
    }

    /// Whether this object's state allows the verb right now.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Destructive rows wear the danger ink.
    pub fn destructive(mut self) -> Self {
        self.tone = Tone::Destructive;
        self
    }

    /// How the verb treats what it changes.
    pub fn reversibility(mut self, reversibility: Reversibility) -> Self {
        self.reversibility = reversibility;
        self
    }

    /// What a tooltip or an accessibility hint reads: the effect sentence
    /// when the host gave one, else the label.
    pub fn hint(&self) -> SharedString {
        if self.effect.is_empty() {
            self.label.clone()
        } else {
            self.effect.clone()
        }
    }

    /// The row the shortcut sheet prints, when the verb answers to a chord.
    /// The sheet's own row type is `(keys, label)`; a verb with no binding
    /// contributes no row, so the sheet can never list a key the window
    /// does not handle.
    pub fn shortcut_row(&self) -> Option<(SharedString, SharedString)> {
        self.keys.clone().map(|keys| (keys, self.label.clone()))
    }

    /// The tooltip view factory for an element bound to this verb.
    pub fn tooltip(&self) -> impl Fn(&mut Window, &mut gpui::App) -> gpui::AnyView + 'static {
        crate::tooltip::tooltip_text(self.hint())
    }

    /// The context-menu row for this verb, drawn with the kit's one menu-row
    /// chrome. A disabled verb stays visible, dimmed, and does not run.
    pub fn menu_row(
        &self,
        id: impl Into<ElementId>,
        text_size: f32,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        controls::menu_row_inner(
            id,
            self.label.clone(),
            self.icon.map(|glyph| (glyph, palette::text_dim())),
            self.keys.clone(),
            self.tone == Tone::Destructive,
            self.enabled,
            text_size,
            on_click,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{ActionSpec, Reversibility};

    #[test]
    fn the_hint_reads_the_effect_or_falls_back_to_the_label() {
        let bare = ActionSpec::new("stage", "Stage");
        assert_eq!(bare.hint(), "Stage");

        let counted = ActionSpec::new("stage-all", "Stage all").effect("Stage all 3 files in src/");
        assert_eq!(counted.hint(), "Stage all 3 files in src/");
    }

    #[test]
    fn only_a_real_binding_prints_a_shortcut_row() {
        let bare = ActionSpec::new("discard", "Discard");
        assert_eq!(bare.shortcut_row(), None);

        let bound = ActionSpec::new("open-editor", "Open in editor").keys("O");
        let (keys, label) = bound.shortcut_row().expect("a bound verb has a row");
        assert_eq!(keys, "O");
        assert_eq!(label, "Open in editor");
    }

    #[test]
    fn the_reversibility_class_decides_the_confirmation_and_undo() {
        assert!(!Reversibility::Safe.asks_twice());
        assert!(!Reversibility::Safe.offers_undo());
        assert!(!Reversibility::Undoable.asks_twice());
        assert!(Reversibility::Undoable.offers_undo());
        assert!(Reversibility::Irreversible.asks_twice());
        assert!(!Reversibility::Irreversible.offers_undo());
    }

    #[test]
    fn a_new_verb_is_plain_enabled_and_safe() {
        let spec = ActionSpec::new("refresh", "Refresh");
        assert!(spec.enabled);
        assert_eq!(spec.tone, super::Tone::Plain);
        assert_eq!(spec.reversibility, Reversibility::Safe);
        assert_eq!(spec.icon, None);
        assert_eq!(spec.keys, None);
    }
}
