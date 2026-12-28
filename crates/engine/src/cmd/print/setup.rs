use super::layout::known_paper;
use super::{Json, MAX_COLS, MAX_ROWS, Orientation, PageOrder, PrintSettings, RangeRef, Result, bad, bool_param, f64_param, split_sheet, str_param};

/// A repeated run of rows or columns to set (`Some(None)` clears it).
type Titles = Option<Option<(u32, u32)>>;

/// Print settings to change, as `pageLayout.pageSetup` takes them. The same choices given to a
/// print command hold for that print only: they change a copy of the sheet's settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SetupChanges {
    orientation: Option<Orientation>,
    page_order: Option<PageOrder>,
    paper: Option<String>,
    margins: [Option<f32>; 6],
    title_rows: Titles,
    title_cols: Titles,
    print_area: Option<Option<RangeRef>>,
    row_breaks: Option<Vec<u32>>,
    col_breaks: Option<Vec<u32>>,
    scale: Option<u16>,
    fit_width: Option<u16>,
    fit_height: Option<u16>,
    fit_page: Option<bool>,
    center_h: Option<bool>,
    center_v: Option<bool>,
    gridlines: Option<bool>,
    headings: Option<bool>,
    header: Option<String>,
    footer: Option<String>,
}

impl SetupChanges {
    pub(super) fn from_params(p: &Json, cmd: &str) -> Result<SetupChanges> {
        let orientation = match str_param(p, "orientation") {
            None => None,
            Some("portrait") => Some(Orientation::Portrait),
            Some("landscape") => Some(Orientation::Landscape),
            Some(o) => return Err(bad(cmd, format!("orientation must be portrait or landscape, not `{o}`"))),
        };
        let page_order = match p.get("pageOrder") {
            None => None,
            Some(v) => match v.as_str().and_then(PageOrder::parse) {
                Some(o) => Some(o),
                None => {
                    let shown = v.as_str().map_or_else(|| v.to_string(), str::to_string);
                    return Err(bad(cmd, format!("pageOrder must be downThenOver or overThenDown, not `{shown}`")));
                }
            },
        };
        let paper = match str_param(p, "paper") {
            None => None,
            Some(name) => {
                known_paper(name).ok_or_else(|| bad(cmd, format!("unknown paper size `{name}`")))?;
                Some(name.trim().to_string())
            }
        };
        let margin_src = p.get("margins").filter(|m| m.is_object()).unwrap_or(p);
        let mut margins: [Option<f32>; 6] = [None; 6];
        for (i, key) in ["left", "right", "top", "bottom", "header", "footer"].iter().enumerate() {
            if let Some(v) = f64_param(margin_src, key).or_else(|| f64_param(p, key)) {
                if !v.is_finite() || v < 0.0 {
                    return Err(bad(cmd, format!("margin `{key}` must be a non-negative number of inches")));
                }
                margins[i] = Some(v.min(20.0) as f32);
            }
        }
        let parse_rows = |key: &str| -> Result<Option<Option<(u32, u32)>>> {
            match p.get(key) {
                None => Ok(None),
                Some(Json::Null) => Ok(Some(None)),
                Some(Json::String(t)) if t.trim().is_empty() => Ok(Some(None)),
                Some(Json::String(t)) => {
                    let r = RangeRef::parse(split_sheet(t).1).ok_or_else(|| bad(cmd, format!("`{key}` is not a row range: `{t}`")))?;
                    Ok(Some(Some((r.start.row, r.end.row))))
                }
                Some(_) => Err(bad(cmd, format!("`{key}` must be text like \"1:2\""))),
            }
        };
        let parse_cols = |key: &str| -> Result<Option<Option<(u32, u32)>>> {
            match p.get(key) {
                None => Ok(None),
                Some(Json::Null) => Ok(Some(None)),
                Some(Json::String(t)) if t.trim().is_empty() => Ok(Some(None)),
                Some(Json::String(t)) => {
                    let r = RangeRef::parse(split_sheet(t).1).ok_or_else(|| bad(cmd, format!("`{key}` is not a column range: `{t}`")))?;
                    Ok(Some(Some((r.start.col, r.end.col))))
                }
                Some(_) => Err(bad(cmd, format!("`{key}` must be text like \"A:B\""))),
            }
        };
        let title_rows = parse_rows("titleRows")?;
        let title_cols = parse_cols("titleCols")?;
        let print_area = match p.get("printArea") {
            None => None,
            Some(Json::Null) => Some(None),
            Some(Json::String(t)) if t.trim().is_empty() => Some(None),
            Some(Json::String(t)) => {
                Some(Some(RangeRef::parse(split_sheet(t).1).ok_or_else(|| bad(cmd, format!("`printArea` is not a range: `{t}`")))?))
            }
            Some(_) => return Err(bad(cmd, "`printArea` must be a range like \"A1:F50\"")),
        };
        let row_breaks: Option<Vec<u32>> = p.get("rowBreaks").and_then(Json::as_array).map(|a| {
            let mut v: Vec<u32> = a
                .iter()
                .filter_map(|x| x.as_u64().or_else(|| x.as_str().and_then(|t| t.trim().parse().ok())))
                .filter(|r| *r >= 2 && *r <= MAX_ROWS as u64)
                .map(|r| r as u32 - 1)
                .take(1026)
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        });
        let col_breaks: Option<Vec<u32>> = p.get("colBreaks").and_then(Json::as_array).map(|a| {
            let mut v: Vec<u32> = a
                .iter()
                .filter_map(|x| match x {
                    Json::String(t) => gridcraft_core::letters_to_col(t.trim().trim_start_matches('$')),
                    Json::Number(n) => n.as_u64().filter(|c| *c >= 2 && *c <= MAX_COLS as u64).map(|c| c as u32 - 1),
                    _ => None,
                })
                .filter(|c| *c >= 1)
                .take(1026)
                .collect();
            v.sort_unstable();
            v.dedup();
            v
        });
        let scale = f64_param(p, "scale").filter(|v| v.is_finite()).map(|v| v.clamp(10.0, 400.0).round() as u16);
        let fit_width = p.get("fitWidth").map(|v| v.as_u64().unwrap_or(0).min(32767) as u16);
        let fit_height = p.get("fitHeight").map(|v| v.as_u64().unwrap_or(0).min(32767) as u16);
        let fit_page = bool_param(p, "fitToPage");
        let header = str_param(p, "header").map(|t| t.chars().take(255).collect::<String>());
        let footer = str_param(p, "footer").map(|t| t.chars().take(255).collect::<String>());
        Ok(SetupChanges {
            orientation,
            page_order,
            paper,
            margins,
            title_rows,
            title_cols,
            print_area,
            row_breaks,
            col_breaks,
            scale,
            fit_width,
            fit_height,
            fit_page,
            center_h: bool_param(p, "centerH"),
            center_v: bool_param(p, "centerV"),
            gridlines: bool_param(p, "gridlines"),
            headings: bool_param(p, "headings"),
            header,
            footer,
        })
    }

    pub(super) fn apply(&self, pr: &mut PrintSettings) {
        if let Some(o) = self.orientation {
            pr.orientation = o;
        }
        if let Some(pp) = &self.paper {
            pr.paper = pp.clone();
            pr.paper_given = true;
        }
        for (i, m) in self.margins.iter().enumerate() {
            if let (Some(v), Some(slot)) = (m, pr.margins.get_mut(i)) {
                *slot = *v;
            }
        }
        if let Some(sc) = self.scale {
            pr.scale = sc;
            pr.scale_given = true;
            pr.fit_to = None;
        }
        if self.fit_width.is_some() || self.fit_height.is_some() {
            let (cw, ch) = pr.fit_to.unwrap_or((1, 1));
            pr.fit_to = Some((self.fit_width.unwrap_or(cw), self.fit_height.unwrap_or(ch)));
        }
        match self.fit_page {
            Some(true) => pr.fit_to = Some((1, 1)),
            Some(false) => pr.fit_to = None,
            None => {}
        }
        for (new, slot) in [
            (self.center_h, &mut pr.center_h),
            (self.center_v, &mut pr.center_v),
            (self.gridlines, &mut pr.gridlines),
            (self.headings, &mut pr.headings),
        ] {
            if let Some(v) = new {
                *slot = v;
            }
        }
        if let Some(h) = &self.header {
            pr.header = h.clone();
        }
        if let Some(f) = &self.footer {
            pr.footer = f.clone();
        }
        if let Some(a) = self.print_area {
            pr.print_area = a;
        }
        if let Some(t) = self.title_rows {
            pr.title_rows = t;
        }
        if let Some(t) = self.title_cols {
            pr.title_cols = t;
        }
        if let Some(b) = &self.row_breaks {
            pr.row_breaks = b.clone();
        }
        if let Some(b) = &self.col_breaks {
            pr.col_breaks = b.clone();
        }
        if let Some(o) = self.page_order {
            pr.page_order = o;
        }
    }
}
