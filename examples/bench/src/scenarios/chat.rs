//! Live chat: a message appended every 200 ms to a virtualized list, while
//! the benchmark scrolls it.

use std::rc::Rc;

use nilk::prelude::*;

use super::Lcg;

/// Messages before the first tick.
pub const INITIAL: usize = 40;

/// The most messages kept: older ones drop off, so every tick does the same
/// work however long a benchmark runs.
pub const KEEP: usize = 500;

const WORDS: &[&str] = &[
    "ok", "sure", "on", "my", "way", "see", "you", "at", "the", "station", "did", "it", "build",
    "ship", "today", "lunch", "later", "nice", "that", "works", "now", "again", "thanks",
];

#[derive(PartialEq, Debug)]
pub struct Message {
    pub id: usize,
    pub mine: bool,
    pub text: String,
}

pub fn message(id: usize) -> Message {
    let mut rng = Lcg::new(id as u64);
    let len = 2 + rng.below(16) as usize;
    let words: Vec<&str> = (0..len)
        .map(|_| WORDS[rng.below(WORDS.len() as u64) as usize])
        .collect();
    Message {
        id,
        mine: rng.below(2) == 0,
        text: words.join(" "),
    }
}

#[derive(Clone)]
pub struct Model {
    pub messages: Signal<Rc<Vec<Rc<Message>>>>,
}

impl Model {
    pub fn new() -> Model {
        Model {
            messages: Signal::new(Rc::new((0..INITIAL).map(|i| Rc::new(message(i))).collect())),
        }
    }

    pub fn tick(&self) {
        self.messages.update(|list| {
            let id = list.last().map_or(0, |m| m.id + 1);
            let list = Rc::make_mut(list);
            if list.len() >= KEEP {
                list.remove(0);
            }
            list.push(Rc::new(message(id)));
        });
    }
}

impl Default for Model {
    fn default() -> Self {
        Model::new()
    }
}

fn bubble_decoration(mine: bool) -> BoxDecoration {
    let color = if mine {
        Colors::INDIGO
    } else {
        Color::new(0xFFE8_E8EE)
    };
    BoxDecoration::new()
        .color(color)
        .border_radius(BorderRadius::circular(12))
}

fn bubble_text(mine: bool) -> TextStyle {
    let color = if mine { Colors::WHITE } else { Colors::BLACK };
    TextStyle::new().color(color)
}

fn side(mine: bool) -> Alignment {
    if mine {
        Alignment::CENTER_RIGHT
    } else {
        Alignment::CENTER_LEFT
    }
}

pub fn builder(m: &Model) -> Widget {
    let messages = m.messages.get();
    ListView::builder()
        .item_count(messages.len())
        .item_builder(move |i| -> Widget {
            let msg = &messages[i];
            Padding::new()
                .padding(EdgeInsets::symmetric(12, 4))
                .key(msg.id)
                .child(
                    Align::new().alignment(side(msg.mine)).child(
                        Container::new()
                            .decoration(bubble_decoration(msg.mine))
                            .padding(EdgeInsets::all(10))
                            .child(Text::new(msg.text.clone()).style(bubble_text(msg.mine))),
                    ),
                )
                .into()
        })
        .into()
}

pub fn ui(m: &Model) -> Widget {
    let messages = m.messages.get();
    ui! {
        ListView::builder(
            item_count: messages.len(),
            item_builder: move |i| -> Widget {
                let msg = &messages[i];
                ui! {
                    Padding(padding: EdgeInsets::symmetric(12, 4), key: msg.id, child: Align(
                        alignment: side(msg.mine),
                        child: Container(
                            decoration: bubble_decoration(msg.mine),
                            padding: EdgeInsets::all(10),
                            child: Text(msg.text.clone(), style: bubble_text(msg.mine)),
                        ),
                    ))
                }
            },
        )
    }
}

pub fn rsx(m: &Model) -> Widget {
    let messages = m.messages.get();
    let count = messages.len();
    rsx! {
        <ListView::builder
            item_count={count}
            item_builder={move |i| -> Widget {
                let msg = &messages[i];
                rsx! {
                    <Padding padding={EdgeInsets::symmetric(12, 4)} key={msg.id}>
                        <Align alignment={side(msg.mine)}>
                            <Container decoration={bubble_decoration(msg.mine)} padding={EdgeInsets::all(10)}>
                                <Text style={bubble_text(msg.mine)}>{msg.text.clone()}</Text>
                            </Container>
                        </Align>
                    </Padding>
                }
            }}
        />
    }
}
