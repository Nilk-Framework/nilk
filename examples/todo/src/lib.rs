//! `rsx!` demo: a todo list written the React Native way. A `TextInput`
//! adds todos on submit, a `FlatList` shows them, tapping a title marks it
//! done, and every style lives in one `StyleSheet!`.
//!
//! Each piece maps to a Flutter-style widget underneath: `View` is a
//! `Column` (or `Row`) in a `Container`, `TextInput` is a `TextField`,
//! `FlatList` is a `ListView`.

use nilk::prelude::*;

#[derive(Clone, PartialEq)]
pub struct Todo {
    pub id: u32,
    pub title: String,
    pub done: bool,
}

const INK: Color = Color::new(0xFF1F_1F1F);
const MUTED: Color = Color::new(0xFF8A_8A8A);
const PRIMARY: Color = Color::new(0xFF4F_46E5);

StyleSheet! {
    styles {
        screen: { flex: 1, padding: 16, gap: 12, align_items: AlignItems::Stretch },
        heading: { font_size: 26, font_weight: FontWeight::BOLD, color: INK },
        count: { font_size: 13, color: MUTED },
        input: { padding_horizontal: 12, border_width: 1, border_color: PRIMARY, border_radius: 8 },
        row: {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            gap: 8,
            padding_vertical: 6,
        },
        title_box: { flex: 1, align_items: AlignItems::Start },
        title: { font_size: 17, color: INK },
        done: { font_size: 17, color: MUTED },
        separator: { height: 1, background_color: Color::new(0xFFE0_E0E0) },
        empty: { font_size: 15, color: MUTED, text_align: TextAlign::Center },
    }
}

#[component]
pub fn App() -> Widget {
    let todos = use_signal(|| {
        vec![Todo {
            id: 0,
            title: "Try rsx!".to_string(),
            done: false,
        }]
    });
    let draft = use_signal(String::new);
    let next_id = use_signal(|| 1u32);
    let left = todos.with(|t| t.iter().filter(|t| !t.done).count());
    let any_done = todos.with(|t| t.iter().any(|t| t.done));

    let add = move |title: String| {
        let title = title.trim().to_string();
        if title.is_empty() {
            return;
        }
        let id = next_id.peek();
        next_id.set(id + 1);
        todos.update(|t| {
            t.push(Todo {
                id,
                title,
                done: false,
            })
        });
        draft.set(String::new());
    };
    let toggle = move |id: u32| {
        todos.update(|t| {
            if let Some(t) = t.iter_mut().find(|t| t.id == id) {
                t.done = !t.done;
            }
        })
    };
    let remove = move |id: u32| todos.update(|t| t.retain(|t| t.id != id));

    rsx! {
        <SafeArea>
            <View style={styles.screen}>
                <Text style={styles.heading}>"Todos"</Text>
                <Text style={styles.count}>"{left} left"</Text>
                <View style={styles.input}>
                    <TextInput
                        value={draft()}
                        placeholder="What needs doing?"
                        on_change_text={move |s| draft.set(s)}
                        on_submit_editing={add}
                        return_key_type={TextInputAction::Done}
                    />
                </View>
                if todos.with(Vec::is_empty) {
                    <Text style={styles.empty}>"Nothing to do."</Text>
                }
                <Expanded>
                    <FlatList
                        data={todos()}
                        render_item={move |todo: &Todo, _| {
                            let id = todo.id;
                            rsx! {
                                <View style={styles.row} key={id}>
                                    <View style={styles.title_box}>
                                        <GestureDetector on_tap={move |_| toggle(id)}>
                                            <Text style={if todo.done { styles.done } else { styles.title }}>
                                                {if todo.done { format!("✓ {}", todo.title) } else { todo.title.clone() }}
                                            </Text>
                                        </GestureDetector>
                                    </View>
                                    <Button label="Delete" on_press={move |_| remove(id)} />
                                </View>
                            }
                        }}
                        item_separator={|_| <View style={styles.separator} />}
                    />
                </Expanded>
                <Button
                    label="Clear done"
                    enabled={any_done}
                    on_press={move |_| todos.update(|t| t.retain(|t| !t.done))}
                />
            </View>
        </SafeArea>
    }
}

#[cfg(target_os = "android")]
nilk_android::export_app!(App);

#[cfg(target_os = "ios")]
nilk_ios::export_app!(App);
