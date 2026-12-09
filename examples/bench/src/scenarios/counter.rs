//! A counter written 1,000 times per second: the cost of one small update.

use nilk::prelude::*;

#[derive(Clone)]
pub struct Model {
    pub count: Signal<u64>,
}

impl Model {
    pub fn new() -> Model {
        Model {
            count: Signal::new(0),
        }
    }

    pub fn tick(&self) {
        self.count.update(|c| *c += 1);
    }
}

impl Default for Model {
    fn default() -> Self {
        Model::new()
    }
}

fn big() -> TextStyle {
    TextStyle::new().font_size(48).font_weight(FontWeight::BOLD)
}

pub fn builder(m: &Model) -> Widget {
    let count = m.count;
    Center::new()
        .child(Column::new().spacing(8).children(widgets![
            Text::new(format!("{count}")).style(big()),
            Text::new("1,000 writes per second"),
        ]))
        .into()
}

pub fn ui(m: &Model) -> Widget {
    let count = m.count;
    ui! {
        Center(child: Column(spacing: 8, children: [
            Text("{count}", style: big()),
            Text("1,000 writes per second"),
        ]))
    }
}

pub fn rsx(m: &Model) -> Widget {
    let count = m.count;
    rsx! {
        <Center>
            <Column spacing={8}>
                <Text style={big()}>"{count}"</Text>
                <Text>"1,000 writes per second"</Text>
            </Column>
        </Center>
    }
}
