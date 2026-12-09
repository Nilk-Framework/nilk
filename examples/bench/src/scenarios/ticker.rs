//! A stock ticker: 200 quotes, every one of them changing every 100 ms.

use nilk::prelude::*;

use super::{Lcg, bold};

pub const ROWS: usize = 200;

#[derive(Clone, PartialEq, Debug)]
pub struct Quote {
    pub id: usize,
    pub symbol: String,
    /// In cents.
    pub price: i64,
    /// Since the last tick, in cents.
    pub change: i64,
}

impl Quote {
    pub fn price_text(&self) -> String {
        format!("{}.{:02}", self.price / 100, self.price % 100)
    }

    pub fn change_text(&self) -> String {
        let sign = if self.change < 0 { '-' } else { '+' };
        let c = self.change.abs();
        format!("{sign}{}.{:02}", c / 100, c % 100)
    }

    pub fn change_style(&self) -> TextStyle {
        let color = if self.change < 0 {
            Colors::RED
        } else {
            Colors::GREEN
        };
        TextStyle::new().color(color)
    }
}

#[derive(Clone)]
pub struct Model {
    pub quotes: Signal<Vec<Quote>>,
    rng: Signal<Lcg>,
}

impl Model {
    pub fn new() -> Model {
        let mut rng = Lcg::new(7);
        let quotes = (0..ROWS)
            .map(|id| Quote {
                id,
                symbol: format!("SYM{id:03}"),
                price: 1_000 + rng.below(100_000) as i64,
                change: 0,
            })
            .collect();
        Model {
            quotes: Signal::new(quotes),
            rng: Signal::new(rng),
        }
    }

    /// Every quote moves by up to 50 cents either way.
    pub fn tick(&self) {
        let mut rng = self.rng.peek();
        self.quotes.update(|quotes| {
            for q in quotes {
                q.change = rng.below(101) as i64 - 50;
                q.price = (q.price + q.change).max(1);
            }
        });
        self.rng.set(rng);
    }
}

impl Default for Model {
    fn default() -> Self {
        Model::new()
    }
}

pub fn builder(m: &Model) -> Widget {
    let rows: Vec<Widget> = m
        .quotes
        .get()
        .into_iter()
        .map(|q| {
            Padding::new()
                .padding(EdgeInsets::symmetric(16, 6))
                .key(q.id)
                .child(Row::new().children(widgets![
                    Text::new(q.symbol.clone()).style(bold()),
                    Spacer::new(),
                    Text::new(q.price_text()),
                    SizedBox::new().width(12),
                    Text::new(q.change_text()).style(q.change_style()),
                ]))
                .into()
        })
        .collect();
    SingleChildScrollView::new()
        .child(Column::new().children(rows))
        .into()
}

pub fn ui(m: &Model) -> Widget {
    let quotes = m.quotes.get();
    ui! {
        SingleChildScrollView(child: Column(children: [
            for q in quotes {
                Padding(padding: EdgeInsets::symmetric(16, 6), key: q.id, child: Row(children: [
                    Text(q.symbol.clone(), style: bold()),
                    Spacer(),
                    Text(q.price_text()),
                    SizedBox(width: 12),
                    Text(q.change_text(), style: q.change_style()),
                ]))
            },
        ]))
    }
}

pub fn rsx(m: &Model) -> Widget {
    let quotes = m.quotes.get();
    rsx! {
        <SingleChildScrollView>
            <Column>
                for q in quotes {
                    <Padding padding={EdgeInsets::symmetric(16, 6)} key={q.id}>
                        <Row>
                            <Text style={bold()}>{q.symbol.clone()}</Text>
                            <Spacer />
                            <Text>{q.price_text()}</Text>
                            <SizedBox width={12} />
                            <Text style={q.change_style()}>{q.change_text()}</Text>
                        </Row>
                    </Padding>
                }
            </Column>
        </SingleChildScrollView>
    }
}
