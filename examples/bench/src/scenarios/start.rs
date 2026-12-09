//! A static settings-style screen of about 200 widgets, for the time to
//! the first frame.

use nilk::prelude::*;

use super::{bold, muted};

pub const ROWS: usize = 40;

pub fn label(i: usize) -> String {
    format!("Setting {}", i + 1)
}

pub fn value(i: usize) -> String {
    if i.is_multiple_of(3) {
        "On".to_string()
    } else {
        format!("{} items", i * 3)
    }
}

pub fn builder() -> Widget {
    let rows: Vec<Widget> = (0..ROWS)
        .map(|i| {
            Padding::new()
                .padding(EdgeInsets::symmetric(16, 10))
                .child(Row::new().children(widgets![
                    Text::new(label(i)),
                    Spacer::new(),
                    Text::new(value(i)).style(muted()),
                ]))
                .into()
        })
        .collect();
    SingleChildScrollView::new()
        .child(Column::new().children(widgets![
            Padding::new()
                .padding(EdgeInsets::all(16))
                .child(Text::new("Settings").style(bold().font_size(22))),
            rows,
        ]))
        .into()
}

pub fn ui() -> Widget {
    ui! {
        SingleChildScrollView(child: Column(children: [
            Padding(padding: EdgeInsets::all(16), child: Text("Settings", style: bold().font_size(22))),
            for i in 0..ROWS {
                Padding(padding: EdgeInsets::symmetric(16, 10), child: Row(children: [
                    Text(label(i)),
                    Spacer(),
                    Text(value(i), style: muted()),
                ]))
            },
        ]))
    }
}

pub fn rsx() -> Widget {
    rsx! {
        <SingleChildScrollView>
            <Column>
                <Padding padding={EdgeInsets::all(16)}>
                    <Text style={bold().font_size(22)}>"Settings"</Text>
                </Padding>
                for i in 0..ROWS {
                    <Padding padding={EdgeInsets::symmetric(16, 10)}>
                        <Row>
                            <Text>{label(i)}</Text>
                            <Spacer />
                            <Text style={muted()}>{value(i)}</Text>
                        </Row>
                    </Padding>
                }
            </Column>
        </SingleChildScrollView>
    }
}
