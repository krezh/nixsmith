use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use crate::spring::Spring;

/// Left, top, width and height.
pub type Place = [Spring; 4];

/// An item of a list as it was before a change.
pub struct Item {
    pub element: HtmlElement,
    pub place: Place,
    pub is_open: bool,
    /// How wide its log is.
    pub log_width: i32,
    /// How far its log is scrolled.
    pub scrolled: i32,
}

impl Item {
    /// `place` is where it is now, if it is moving.
    pub fn read(element: HtmlElement, place: Option<Place>) -> Self {
        let classes = element.class_list();
        Self {
            place: place.unwrap_or_else(|| rest(&element).map(Spring::resting)),
            is_open: classes.contains("open") || element.has_attribute("data-shut"),
            log_width: find(&element, ":scope > .fold > div").map_or(0, |log| log.offset_width()),
            scrolled: find(&element, ".lines").map_or(0, |lines| lines.scroll_top()),
            element,
        }
    }
}

/// Where the page puts it.
pub fn rest(element: &HtmlElement) -> [i32; 4] {
    [
        element.offset_left(),
        element.offset_top(),
        element.offset_width(),
        element.offset_height(),
    ]
}

pub fn items(list: &Element) -> Vec<HtmlElement> {
    let children = list.children();
    let children = (0..children.length()).filter_map(|index| children.item(index));
    children.filter_map(|child| child.dyn_into().ok()).collect()
}

pub fn find(element: &Element, what: &str) -> Option<HtmlElement> {
    element.query_selector(what).ok()??.dyn_into().ok()
}
