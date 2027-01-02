//! Generic `#[component]`s: the type parameter is inferred from the props
//! in builders, `ui!` and `rsx!`.

use std::cell::RefCell;
use std::fmt::{Debug, Display};
use std::rc::Rc;

use nilk::prelude::*;
use nilk_test::TestApp;

/// The component from issue #29: a list of any item type.
#[component]
fn Picker<T: Clone + PartialEq + Display + 'static>(
    items: Vec<T>,
    on_pick: EventHandler<T>,
) -> Widget {
    let buttons = items.into_iter().map(move |item| {
        let on_pick = on_pick.clone();
        Button::new()
            .label(format!("Pick {item}"))
            .on_pressed(move |_| on_pick.call(item.clone()))
    });
    Column::new().children(buttons).into()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Size {
    Small,
    Large,
}

impl Display for Size {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        Debug::fmt(self, f)
    }
}

const SIZES: [Size; 2] = [Size::Small, Size::Large];

#[component]
fn PickerBuilder(#[props(default)] picked: Handle) -> Widget {
    Picker::new()
        .items(SIZES.to_vec())
        .on_pick(move |s| picked.push(s))
        .into()
}

#[component]
fn PickerUi(#[props(default)] picked: Handle) -> Widget {
    ui! { Picker(items: SIZES.to_vec(), on_pick: move |s| picked.push(s)) }
}

#[component]
fn PickerRsx(#[props(default)] picked: Handle) -> Widget {
    rsx! { <Picker items={SIZES.to_vec()} on_pick={move |s| picked.push(s)} /> }
}

/// What was picked, shared with the test.
#[derive(Clone, Default)]
struct Handle(Rc<RefCell<Vec<Size>>>);

impl PartialEq for Handle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Handle {
    fn push(&self, s: Size) {
        self.0.borrow_mut().push(s);
    }
}

#[test]
fn a_generic_component_works_in_every_syntax() {
    let picked = Handle::default();
    let roots: [Widget; 3] = [
        PickerBuilder::new().picked(picked.clone()).into(),
        PickerUi::new().picked(picked.clone()).into(),
        PickerRsx::new().picked(picked.clone()).into(),
    ];
    for root in roots {
        let mut app = TestApp::new(root);
        app.press_button("Pick Large");
        app.press_button("Pick Small");
        assert_eq!(picked.0.take(), [Size::Large, Size::Small]);
    }
}

/// Bounds in a `where` clause, an optional prop of the parameter's type, and
/// a const parameter.
#[component]
fn Grid<T, const N: usize>(cells: [T; N], selected: Option<T>, title: String) -> Widget
where
    T: Clone + PartialEq + Display + 'static,
{
    let cells = cells.into_iter().map(|c| {
        let mark = if selected.as_ref() == Some(&c) {
            "*"
        } else {
            ""
        };
        format!("{c}{mark}")
    });
    let line = cells.collect::<Vec<_>>().join(" ");
    ui! { Text("{title} ({N}): {line}") }
}

#[test]
fn where_clauses_options_and_const_parameters() {
    let app = TestApp::new(ui! { Grid(title: "Sizes", cells: [1, 2, 3], selected: 2) });
    assert!(app.tree().contains("Sizes (3): 1 2* 3"), "{}", app.tree());
    drop(app);
    let app = TestApp::new(Grid::new().cells(["a", "b"]).title("Letters"));
    assert!(app.tree().contains("Letters (2): a b"), "{}", app.tree());
}

/// Counts presses, to see whether its state is kept.
#[component]
fn Tally<T: Clone + PartialEq + Display + 'static>(value: T) -> Widget {
    let mut presses = use_signal(|| 0);
    ui! { Button(label: "{value} pressed {presses}", on_pressed: move |_| presses += 1) }
}

#[component]
fn Swap() -> Widget {
    let mut step = use_signal(|| 0);
    let tally: Widget = match step() {
        0 => Tally::new().value(1).into(),
        1 => Tally::new().value(2).into(),
        _ => Tally::new().value("two").into(),
    };
    ui! {
        Column(children: [
            Button(label: "next", on_pressed: move |_| step += 1),
            {tally},
        ])
    }
}

#[test]
fn each_type_is_a_component_of_its_own() {
    let mut app = TestApp::new(Swap::new());
    app.press_button("1 pressed 0");
    app.press_button("next");
    // The same type with another value: updated, and its state is kept.
    assert!(app.tree().contains("2 pressed 1"), "{}", app.tree());
    app.press_button("next");
    // Another type: mounted afresh.
    assert!(app.tree().contains("two pressed 0"), "{}", app.tree());
}
