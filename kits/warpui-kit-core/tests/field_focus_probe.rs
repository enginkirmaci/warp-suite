//! The field box is the field's surface, never its focus owner.
//!
//! One focus handle owns one accessibility node, and that node belongs to
//! gpui-component's editor inside the box (it registers the `TextInput` role,
//! label, placeholder and value). The box used to track the same handle, which
//! made the focused element an id with no role: GPUI logged
//! `focused element ... has no accessibility node` on every accessible frame
//! and a screen reader announced the whole window instead of the field being
//! typed in.
//!
//! What the box still owes the field is behaviour, and that is what this probe
//! reads back: a press anywhere in it — including the padding outside the
//! widget — focuses the widget, typing lands in that state, and the next field
//! is reached the same way. The second focus claim cannot be seen in laid-out
//! bounds, so the guard is the behaviour it could have broken.

use gpui::prelude::*;
use gpui::{Context, IntoElement, Render, TestAppContext, Window, div};
use gpui_kit::component::input::InputState;
use warpui_kit_core::field;

struct Form {
    email: gpui::Entity<InputState>,
    name: gpui::Entity<InputState>,
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(field::text("email", &self.email, window, cx))
            .child(field::text("name", &self.name, window, cx))
    }
}

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| drop(window.draw(cx)));
    cx.run_until_parked();
}

fn value(cx: &mut gpui::VisualTestContext, state: &gpui::Entity<InputState>) -> String {
    state.read_with(cx, |state, _| state.value().to_string())
}

#[gpui_kit::gpui::test]
fn a_press_in_the_box_padding_focuses_the_widget_and_typing_lands(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_form, cx) = cx.add_window_view(|window, cx| Form {
        email: cx.new(|cx| InputState::new(window, cx).placeholder("email")),
        name: cx.new(|cx| InputState::new(window, cx).placeholder("name")),
    });
    draw(cx);
    let (email, name) = _form.read_with(cx, |form, _| (form.email.clone(), form.name.clone()));

    let email_box = cx
        .debug_bounds("email")
        .expect("the family field draws its box");
    // The box's 10 px inset sits outside the widget's hitbox; a press there
    // used to focus the box itself, which is the node without a role.
    let padding = gpui::point(
        email_box.origin.x + gpui::px(4.),
        email_box.origin.y + email_box.size.height / 2.,
    );
    cx.simulate_click(padding, gpui::Modifiers::default());
    draw(cx);

    // Typing only reaches a field whose widget owns focus.
    cx.simulate_keystrokes("hello");
    draw(cx);
    assert_eq!(
        value(cx, &email),
        "hello",
        "a press in the box padding put the caret in the email field",
    );

    // The same path on the next field: the press focuses that widget and the
    // earlier one keeps what it had.
    let name_box = cx
        .debug_bounds("name")
        .expect("the second field draws its box");
    let padding = gpui::point(
        name_box.origin.x + gpui::px(4.),
        name_box.origin.y + name_box.size.height / 2.,
    );
    cx.simulate_click(padding, gpui::Modifiers::default());
    draw(cx);
    cx.simulate_keystrokes("world");
    draw(cx);
    assert_eq!(value(cx, &name), "world", "the second field takes the keys");
    assert_eq!(
        value(cx, &email),
        "hello",
        "and the first field keeps its value",
    );

    // A press inside the widget itself keeps working, and the caret lands
    // where the kit says it should.
    let inside = gpui::point(
        email_box.origin.x + email_box.size.width / 2.,
        email_box.origin.y + email_box.size.height / 2.,
    );
    cx.simulate_click(inside, gpui::Modifiers::default());
    draw(cx);
    cx.simulate_keystrokes("!");
    draw(cx);
    assert!(
        value(cx, &email).contains('!'),
        "a press inside the widget types into it too: {:?}",
        value(cx, &email),
    );
}

#[gpui_kit::gpui::test]
fn the_family_field_keeps_the_shared_shape(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (_form, cx) = cx.add_window_view(|window, cx| Form {
        email: cx.new(|cx| InputState::new(window, cx).placeholder("email")),
        name: cx.new(|cx| InputState::new(window, cx).placeholder("name")),
    });
    draw(cx);
    let email = cx.debug_bounds("email").expect("field draws");
    let name = cx.debug_bounds("name").expect("field draws");
    assert_eq!(email.size.height, name.size.height);
    assert_eq!(email.size.width, name.size.width);
    assert!(
        email.size.height >= gpui::px(32.),
        "the box keeps its shared height ({})",
        email.size.height,
    );
}
