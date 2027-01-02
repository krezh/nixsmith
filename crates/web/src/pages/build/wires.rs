use std::fmt::Write as _;

use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

/// Half of a stop, in pixels.
const HALF: i32 = 14;
/// How wide the bend of a line is.
const BEND: i32 = 26;

struct Line {
    look: String,
    path: String,
    /// About how long it is.
    length: i32,
    stop: HtmlElement,
}

/// Draws the lines from the first stop of a list to all others.
pub fn draw(list: &Element) {
    let Ok(Some(net)) = list.query_selector(":scope > .net") else {
        return;
    };
    let lines = lines(list);
    let looks: Vec<&str> = lines.iter().map(|line| line.look.as_str()).collect();
    let looks = looks.join(" ");
    let before = net.get_attribute("data-looks");
    let mut order: Vec<&Line> = lines.iter().collect();
    // The last one is on top where lines share the same way.
    order.reverse();
    order.sort_by_key(|line| match line.look.as_str() {
        // Only its own branch has its color.
        "warn" => 0,
        "done" | "hit" => 2,
        "run" => 3,
        "bad" => 4,
        _ => 1,
    });
    let running: Vec<&Line> = lines.iter().filter(|line| line.look == "run").collect();
    if before.as_deref() == Some(&looks) {
        // Changed in place, so that nothing starts to move again.
        let paths = net.children();
        for (index, line) in (0..).zip(order.iter().chain(&running)) {
            if let Some(path) = paths.item(index) {
                path.set_attribute("d", &line.path).ok();
            }
        }
        return;
    }
    let mut drawn = String::new();
    for line in &order {
        let Line { look, path, .. } = line;
        let _ = write!(
            drawn,
            r#"<path class="base {look}" pathLength="1" d="{path}"/>"#
        );
    }
    for line in &lines {
        line.stop.remove_attribute("style").ok();
    }
    for (index, line) in running.iter().enumerate() {
        let time = f64::from(line.length.max(130)) / 250.0 + 0.9;
        let wait = 0.9 + index as f64 * 0.5;
        let style = format!("--t:{time:.2}s;--w:{wait:.1}s;--e:{}px", -line.length);
        line.stop.set_attribute("style", &style).ok();
        let _ = write!(
            drawn,
            r#"<path class="go" style="{style}" d="{}"/>"#,
            line.path
        );
    }
    if before.is_some() {
        net.class_list().add_1("still").ok();
    }
    net.set_attribute("data-looks", &looks).ok();
    // Only numbers and the names of states are in it.
    net.set_inner_html(&drawn);
}

fn lines(list: &Element) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = None;
    let rows = list.children();
    for index in 0..rows.length() {
        let row = rows.item(index).and_then(|row| row.dyn_into().ok());
        let Some((row, look)) = row.and_then(|row: HtmlElement| {
            let look = row.get_attribute("data-look")?;
            Some((row, look))
        }) else {
            continue;
        };
        let stop = row.query_selector(":scope > .stop").ok().flatten();
        let Some(stop) = stop.and_then(|stop| stop.dyn_into::<HtmlElement>().ok()) else {
            continue;
        };
        let x = row.offset_left() + stop.offset_left() + HALF;
        let y = row.offset_top() + stop.offset_top() + HALF;
        let Some((from_x, from_y)) = start else {
            start = Some((x, y));
            continue;
        };
        let bend = y - BEND;
        let path = format!("M{from_x} {from_y}V{bend}L{} {y}H{x}", from_x + BEND);
        // The bend is 37 pixels long.
        let length = bend - from_y + 37 + x - from_x - BEND;
        lines.push(Line {
            look,
            path,
            length,
            stop,
        });
    }
    lines
}
