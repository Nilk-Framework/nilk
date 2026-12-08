//! Notes: stack navigation with `Navigator`. A list of notes, and an
//! editor pushed on top of it. The notes live in a signal shared through
//! context; leaving the editor with unsaved changes asks first, whether
//! with its Back button or the system back button.

use nilk::prelude::*;

#[derive(Clone, PartialEq, Debug)]
pub struct Note {
    pub id: u32,
    pub title: String,
    pub body: String,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Route {
    List,
    /// Edit a note, or write a new one (`None`).
    Edit(Option<u32>),
}

/// The notes, for every screen (see `provide_context`).
#[derive(Clone, Copy)]
pub struct Notes(pub Signal<Vec<Note>>);

impl Notes {
    fn get(&self, id: u32) -> Option<Note> {
        self.0.with(|n| n.iter().find(|n| n.id == id).cloned())
    }

    fn save(&self, id: Option<u32>, title: String, body: String) {
        self.0.update(
            |notes| match id.and_then(|id| notes.iter_mut().find(|n| n.id == id)) {
                Some(note) => {
                    note.title = title;
                    note.body = body;
                }
                None => {
                    let id = notes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                    notes.push(Note { id, title, body });
                }
            },
        );
    }

    fn delete(&self, id: u32) {
        self.0.update(|notes| notes.retain(|n| n.id != id));
    }
}

const INK: Color = Color::new(0xFF1F_1F1F);
const MUTED: Color = Color::new(0xFF75_7575);

fn heading() -> TextStyle {
    TextStyle::new()
        .font_size(26)
        .font_weight(FontWeight::BOLD)
        .color(INK)
}

fn note_title() -> TextStyle {
    TextStyle::new()
        .font_size(17)
        .font_weight(FontWeight::W600)
        .color(INK)
}

fn preview() -> TextStyle {
    TextStyle::new().font_size(14).color(MUTED)
}

#[component]
pub fn App() -> Widget {
    let notes = use_signal(|| {
        vec![Note {
            id: 1,
            title: "Welcome".into(),
            body: "Tap a note to edit it; back comes back here.".into(),
        }]
    });
    provide_context(Notes(notes));
    ui! {
        Navigator(initial: Route::List, builder: |route: &Route| match route {
            Route::List => ui! { NoteList() },
            Route::Edit(Some(id)) => ui! { Editor(id: *id) },
            Route::Edit(None) => ui! { Editor() },
        })
    }
}

#[component]
pub fn NoteList() -> Widget {
    let nav = use_navigator::<Route>();
    let notes = use_context::<Notes>().expect("App provides the notes");
    let all = notes.0.get();
    let count = all.len();
    ui! {
        SafeArea(child: Padding(padding: EdgeInsets::all(16), child: Column(
            cross_axis_alignment: CrossAxisAlignment::Stretch,
            spacing: 12,
            children: [
                Row(main_axis_alignment: MainAxisAlignment::SpaceBetween, children: [
                    Text("Notes", style: heading()),
                    Button(label: "New", on_pressed: move |_| nav.push(Route::Edit(None))),
                ]),
                Text("{count} notes", style: preview()),
                Expanded(child: ListView(
                    item_count: count,
                    item_builder: move |i| {
                        let note = all[i].clone();
                        let id = note.id;
                        let first_line = note.body.lines().next().unwrap_or_default().to_string();
                        ui! {
                            GestureDetector(
                                key: id,
                                on_tap: move |_| nav.push(Route::Edit(Some(id))),
                                child: Padding(padding: EdgeInsets::symmetric(0, 10), child: Column(
                                    cross_axis_alignment: CrossAxisAlignment::Start,
                                    spacing: 2,
                                    children: [
                                        Text(note.title, style: note_title()),
                                        Text(first_line, style: preview(), max_lines: 1),
                                    ],
                                )),
                            )
                        }
                    },
                )),
            ],
        )))
    }
}

#[component]
pub fn Editor(id: Option<u32>) -> Widget {
    let nav = use_navigator::<Route>();
    let notes = use_context::<Notes>().expect("App provides the notes");
    let saved = id.and_then(|id| notes.get(id));
    let (title0, body0) = saved.map(|n| (n.title, n.body)).unwrap_or_default();
    let title = use_signal(|| title0.clone());
    let body = use_signal(|| body0.clone());
    let asking = use_signal(|| false);

    // Back (the button below, or the system's) asks before losing edits.
    let dirty = use_memo(move || title() != title0 || body() != body0);
    use_back_handler(move || {
        if dirty() && !asking() {
            asking.set(true);
            true
        } else {
            false
        }
    });
    let back = move |_| {
        if dirty() {
            asking.set(true);
        } else {
            nav.pop();
        }
    };
    let save = move |_| {
        notes.save(id, title.peek(), body.peek());
        nav.pop();
    };
    let heading_text = if id.is_some() {
        "Edit note"
    } else {
        "New note"
    };

    ui! {
        SafeArea(child: Padding(padding: EdgeInsets::all(16), child: Column(
            cross_axis_alignment: CrossAxisAlignment::Stretch,
            spacing: 12,
            children: [
                Row(spacing: 8, children: [
                    Button(label: "Back", on_pressed: back),
                    Expanded(child: Text(heading_text, style: heading())),
                    Button(label: "Save", enabled: dirty() && !title().trim().is_empty(), on_pressed: save),
                ]),
                if asking() {
                    Row(spacing: 8, children: [
                        Expanded(child: Text("Discard your changes?", style: preview())),
                        Button(label: "Keep editing", on_pressed: move |_| asking.set(false)),
                        Button(label: "Discard", on_pressed: move |_| { nav.pop(); }),
                    ])
                },
                TextField(
                    value: title(),
                    on_changed: move |s| title.set(s),
                    decoration: InputDecoration::new().hint_text("Title"),
                ),
                TextField(
                    value: body(),
                    on_changed: move |s| body.set(s),
                    max_lines: 8,
                    decoration: InputDecoration::new().hint_text("Write something"),
                ),
                if let Some(id) = id {
                    Button(label: "Delete", on_pressed: move |_| {
                        notes.delete(id);
                        nav.pop();
                    })
                },
            ],
        )))
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
