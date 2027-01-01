use gloo_timers::callback::Timeout;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::place::{Item, find};

/// As long as the animation in the styles, in milliseconds.
const TIME: u32 = 520;

/// Pushes a picture of one that is gone out of its place, while the new one comes in from below.
pub fn roll(list: &HtmlElement, gone: &Item, new: &HtmlElement) {
    let picture = gone.element.clone_node_with_deep(true);
    let frame = list.clone_node();
    let (Ok(picture), Ok(frame)) = (picture, frame) else {
        return;
    };
    let picture = picture.dyn_into::<HtmlElement>();
    let frame = frame.dyn_into::<HtmlElement>();
    let (Ok(picture), Ok(frame), Some(parent)) = (picture, frame, list.parent_element()) else {
        return;
    };
    for name in [
        "style",
        "data-moves",
        "data-shut",
        "data-front",
        "data-enters",
    ] {
        picture.remove_attribute(name).ok();
    }
    frame.remove_attribute("data-arranged").ok();
    frame.class_list().add_1("leaves").ok();
    frame.set_attribute("aria-hidden", "true").ok();
    let [left, top, width, height] = gone.place.map(|spring| spring.at);
    let left = left + f64::from(list.offset_left());
    let top = top + f64::from(list.offset_top());
    let style = format!("left:{left}px;top:{top}px;width:{width}px;height:{height}px");
    frame.set_attribute("style", &style).ok();
    frame.append_child(&picture).ok();
    parent.append_child(&frame).ok();
    if let Some(lines) = find(&picture, ".lines") {
        lines.set_scroll_top(gone.scrolled);
    }
    new.set_attribute("data-enters", "").ok();
    let new = new.clone();
    let end = move || {
        frame.remove();
        new.remove_attribute("data-enters").ok();
    };
    Timeout::new(TIME, end).forget();
}
