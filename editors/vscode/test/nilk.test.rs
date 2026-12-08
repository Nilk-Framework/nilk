// SYNTAX TEST "source.rust" "Nilk macros"

    ui! { Text("Count: {count}", style: muted()) }
//  ^^^ entity.name.function.macro.rust
//        ^^^^ entity.name.type.widget.nilk
//              ^^^^^ string.quoted.double.rust
//                     ^ punctuation.section.interpolation.begin.nilk
//                      ^^^^^ meta.interpolation.nilk
//                           ^ punctuation.section.interpolation.end.nilk
//                               ^^^^^ variable.parameter.nilk
//                                      ^^^^^ entity.name.function.rust

    ui! { Text("{{literal}}") }
//              ^^ constant.character.escape.nilk
//                ^^^^^^^ - meta.interpolation.nilk

    ui! { Padding(padding: EdgeInsets::all(24), child: Center(child: Text(x))) }
//                         ^^^^^^^^^^ entity.name.type.widget.nilk
//                                     ^^^ entity.name.function.rust
//                                              ^^^^^ variable.parameter.nilk
//                                                     ^^^^^^ entity.name.type.widget.nilk

    ui! { Column(children: [ if done { Text("yes") } else { Spacer() }, for i in items() { Text("{i}") } ]) }
//               ^^^^^^^^ variable.parameter.nilk
//                           ^^ keyword.control.rust
//                                     ^^^^ entity.name.type.widget.nilk
//                                                   ^^^^ keyword.control.rust
//                                                          ^^^^^^ entity.name.type.widget.nilk
//                                                                      ^^^ keyword.control.rust
//                                                                            ^^ keyword.control.rust
//                                                                                         ^^^^ entity.name.type.widget.nilk

    ui! { Button(label: "+1", on_pressed: move |_| { count += 1; }) }
//                                                 ^^^^^^^^^^^^^^^ meta.embedded.expression.nilk
//                                                   ^^^^^ - variable.parameter.nilk

    ui! { Some(Text("a")) }
//        ^^^^ - entity.name.type.widget.nilk
//             ^^^^ entity.name.type.widget.nilk

    rsx! { <View style={styles.row} key={id}>"{left} left"<Button label="Go" /></View> }
//  ^^^^ entity.name.function.macro.rust
//         ^ punctuation.definition.tag.begin.nilk
//          ^^^^ entity.name.tag.nilk
//               ^^^^^ entity.other.attribute-name.nilk
//                    ^ keyword.operator.assignment.nilk
//                     ^^^^^^^^^^^^ meta.embedded.expression.nilk
//                                  ^^^ entity.other.attribute-name.nilk
//                                          ^ punctuation.definition.tag.end.nilk
//                                             ^^^^ meta.interpolation.nilk
//                                                         ^^^^^^ entity.name.tag.nilk
//                                                                      ^^^^ string.quoted.double.rust
//                                                                           ^^ punctuation.definition.tag.end.nilk
//                                                                             ^^ punctuation.definition.tag.begin.nilk
//                                                                               ^^^^ entity.name.tag.nilk

    rsx! { <><Text>"a"</Text></> }
//         ^^ meta.tag.nilk
//                           ^^^ meta.tag.nilk
//            ^^^^ entity.name.tag.nilk

    rsx! { <FlatList item_separator={|_| <View style={styles.sep} />} /> }
//                                        ^^^^ entity.name.tag.nilk
//                                             ^^^^^ entity.other.attribute-name.nilk
//                                                                ^^ punctuation.definition.tag.end.nilk
//                                                                    ^^ punctuation.definition.tag.end.nilk

    rsx! { if empty { <Text>"none"</Text> } else { <Spacer /> } }
//         ^^ keyword.control.rust
//                     ^^^^ entity.name.tag.nilk
//                                          ^^^^ keyword.control.rust
//                                                  ^^^^^^ entity.name.tag.nilk

    rsx! { <Text>{Vec::<u8>::new().len()}</Text> }
//                      ^^ - entity.name.tag.nilk
//                                         ^^^^ entity.name.tag.nilk

    StyleSheet! { styles { row: { flex: 1, color: Color::new(0xFF00_0000) }, } }
//  ^^^^^^^^^^^ entity.name.type.macro.rust
//                ^^^^^^ variable.other.constant.nilk
//                         ^^^ entity.name.type.style.nilk
//                                ^^^^ support.type.property-name.nilk
//                                         ^^^^^ support.type.property-name.nilk

    StyleSheet! { pub(crate) theme { card: { gap: 8 } } }
//                ^^^ storage.modifier.visibility.rust
//                           ^^^^^ variable.other.constant.nilk
//                                   ^^^^ entity.name.type.style.nilk
//                                           ^^^ support.type.property-name.nilk

    let label = text!("{n} items");
//              ^^^^^ entity.name.function.macro.rust
//                      ^ meta.interpolation.nilk

    let plain = format!("{n} items");
//                       ^^^ - meta.interpolation.nilk

    // ui! { Text("in a comment") }
//           ^^^^ - entity.name.type.widget.nilk

    ui! {
        Navigator(initial: Route::List, builder: |route: &Route| match route {
//      ^^^^^^^^^ entity.name.type.widget.nilk

            Route::List => ui! { NoteList() },
//                         ^^^ entity.name.function.macro.rust
//                               ^^^^^^^^ entity.name.type.widget.nilk

        })
    }
    fn after() {}
//  ^^ - meta.macro.nilk.ui
