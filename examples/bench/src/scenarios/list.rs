//! A 10,000-row virtualized list to scroll.

use nilk::prelude::*;

use super::{bold, muted};

pub const ROWS: usize = 10_000;
pub const ROW_HEIGHT: f32 = 64.0;

const PALETTE: &[Color] = &[
    Colors::INDIGO,
    Colors::TEAL,
    Colors::ORANGE,
    Colors::PINK,
    Colors::BLUE,
    Colors::BROWN,
];

fn avatar(i: usize) -> BoxDecoration {
    BoxDecoration::new()
        .color(PALETTE[i % PALETTE.len()])
        .shape(BoxShape::Circle)
}

pub fn title(i: usize) -> String {
    format!("Row {i}")
}

pub fn subtitle(i: usize) -> String {
    format!("Item {} of {ROWS} · {} min ago", i + 1, 1 + (i * 7) % 600)
}

fn row_builder(i: usize) -> Widget {
    Padding::new()
        .padding(EdgeInsets::symmetric(16, 12))
        .child(Row::new().spacing(12).children(widgets![
            Container::new().width(40).height(40).decoration(avatar(i)),
            Expanded::new().child(
                Column::new()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .children(widgets![
                        Text::new(title(i)).style(bold()),
                        Text::new(subtitle(i)).style(muted()),
                    ])
            ),
        ]))
        .into()
}

pub fn builder() -> Widget {
    ListView::builder()
        .item_count(ROWS)
        .item_extent(ROW_HEIGHT)
        .item_builder(row_builder)
        .into()
}

pub fn ui() -> Widget {
    ui! {
        ListView::builder(
            item_count: ROWS,
            item_extent: ROW_HEIGHT,
            item_builder: |i| -> Widget {
                ui! {
                    Padding(padding: EdgeInsets::symmetric(16, 12), child: Row(spacing: 12, children: [
                        Container(width: 40, height: 40, decoration: avatar(i)),
                        Expanded(child: Column(cross_axis_alignment: CrossAxisAlignment::Start, children: [
                            Text(title(i), style: bold()),
                            Text(subtitle(i), style: muted()),
                        ])),
                    ]))
                }
            },
        )
    }
}

pub fn rsx() -> Widget {
    rsx! {
        <ListView::builder
            item_count={ROWS}
            item_extent={ROW_HEIGHT}
            item_builder={|i| -> Widget {
                rsx! {
                    <Padding padding={EdgeInsets::symmetric(16, 12)}>
                        <Row spacing={12}>
                            <Container width={40} height={40} decoration={avatar(i)} />
                            <Expanded>
                                <Column cross_axis_alignment={CrossAxisAlignment::Start}>
                                    <Text style={bold()}>{title(i)}</Text>
                                    <Text style={muted()}>{subtitle(i)}</Text>
                                </Column>
                            </Expanded>
                        </Row>
                    </Padding>
                }
            }}
        />
    }
}
