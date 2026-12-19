//! Card 328 slice 2c-A: the worksheet reader keeps ONE list of a row's children and reuses it for
//! every row. A row must never see the previous row's children.

use crate::xml::{RowItem, parse_rows};

fn rows(xml: &str) -> Vec<(String, Vec<RowItem>)> {
    let mut out = Vec::new();
    parse_rows(xml.as_bytes(), true, &mut |el, items| {
        out.push((el.attr("r").unwrap_or("").to_string(), items.map(<[RowItem]>::to_vec).unwrap_or_default()));
        Ok(())
    })
    .unwrap();
    out
}

#[test]
fn each_row_gets_only_its_own_children() {
    let xml = r#"<worksheet><sheetData>
        <row r="1"><c r="A1" s="1"/><c r="B1" s="2"/><c r="C1" s="3"/></row>
        <row r="2"><c r="A2" s="4"/></row>
        <row r="3"/>
        <row r="4"><c r="A4" s="1"/><c r="B4" t="s"><v>0</v></c></row>
    </sheetData></worksheet>"#;
    let got = rows(xml);
    assert_eq!(got.len(), 4);
    let lens: Vec<usize> = got.iter().map(|(_, i)| i.len()).collect();
    assert_eq!(lens, vec![3, 1, 0, 2]);
    assert!(got[0].1.iter().all(|i| matches!(i, RowItem::Bare(_))));
    assert!(matches!(got[3].1[0], RowItem::Bare(_)));
    assert!(matches!(got[3].1[1], RowItem::Kid(0)));
    // Each row's items equal those of the same row parsed alone.
    for (r, items) in &got {
        let alone = format!(
            r#"<worksheet><sheetData>{}</sheetData></worksheet>"#,
            xml.split("<row ").filter(|p| p.starts_with(&format!("r=\"{r}\""))).map(|p| format!("<row {}", p.split("</sheetData>").next().unwrap().trim())).collect::<String>()
        );
        assert_eq!(&rows(&alone)[0].1, items, "row {r}");
    }
}
