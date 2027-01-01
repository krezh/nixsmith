use js_sys::Date;
use leptos::html;
use leptos::prelude::*;
use leptos::task::{spawn_local, tick};
use wasm_bindgen::JsCast;
use web_sys::{Element, HtmlElement};

use super::moves::{Before, Move};
use super::place::{Item, items};
use crate::motion::is_calm;
use crate::spring::Spring;

/// The longest step of a movement, in seconds. Slow browsers show fewer pictures of it.
const LONGEST: f64 = 0.034;

/// Moves the items of the lists inside an element when something changes. Those lists have
/// `data-arranged`. With the value `rolls`, a new item pushes out the one that had its place.
#[derive(Clone, Copy)]
pub struct Arranger {
    pub inside: NodeRef<html::Div>,
    state: StoredValue<State, LocalStorage>,
}

#[derive(Default)]
struct State {
    moves: Vec<Move>,
    /// When the last picture was drawn, in milliseconds.
    last: f64,
    /// A change was made that is not on the page yet.
    is_changing: bool,
}

impl Arranger {
    pub fn new() -> Self {
        Self {
            inside: NodeRef::new(),
            state: StoredValue::new_local(State::default()),
        }
    }

    /// Follows what should be shown. `next` gets what is shown now.
    pub fn follow<T>(self, next: impl Fn(&T) -> T + Send + Sync + 'static) -> RwSignal<T>
    where
        T: Default + PartialEq + Send + Sync + 'static,
    {
        let shown = RwSignal::new(untrack(|| next(&T::default())));
        Effect::new(move |_| {
            let next = shown.with_untracked(&next);
            if shown.with_untracked(|shown| *shown != next) {
                self.change(move || shown.set(next));
            }
        });
        shown
    }

    /// Changes the page, and lets what is somewhere else afterwards move there.
    pub fn change(self, change: impl FnOnce()) {
        let inside = self.inside.try_get_untracked().flatten();
        let is_changing = self.state.try_with_value(|state| state.is_changing);
        let (Some(inside), Some(false), false) = (inside, is_changing, is_calm()) else {
            return change();
        };
        let before = self.read(&inside);
        self.state.update_value(|state| state.is_changing = true);
        change();
        spawn_local(async move {
            tick().await;
            self.start(before);
        });
    }

    fn read(self, inside: &Element) -> Vec<Before> {
        let Ok(lists) = inside.query_selector_all("[data-arranged]") else {
            return Vec::new();
        };
        let lists = (0..lists.length()).filter_map(|index| lists.item(index));
        let lists = lists.filter_map(|list| list.dyn_into::<HtmlElement>().ok());
        self.state.with_value(|state| {
            let before = lists.filter(is_visible).map(|list| {
                let now = state.moves.iter().find(|moving| moving.list == list);
                let items = items(&list).into_iter().map(|item| {
                    let place = now.and_then(|now| now.place(&item));
                    Item::read(item, place)
                });
                Before {
                    height: now.map_or(Spring::resting(list.offset_height()), |now| now.height),
                    items: items.collect(),
                    list,
                }
            });
            before.collect()
        })
    }

    fn start(self, before: Vec<Before>) {
        let is_first = self.state.try_update_value(|state| {
            state.is_changing = false;
            let was_still = state.moves.is_empty();
            for before in before {
                state.moves.retain(|moving| moving.list != before.list);
                if before.list.is_connected() {
                    state.moves.extend(Move::start(before));
                }
            }
            let is_first = was_still && !state.moves.is_empty();
            if is_first {
                state.last = Date::now();
            }
            is_first
        });
        if is_first == Some(true) {
            request_animation_frame(move || self.draw());
        }
    }

    fn draw(self) {
        let is_moving = self.state.try_update_value(|state| {
            let now = Date::now();
            let seconds = ((now - state.last) / 1000.0).clamp(0.0, LONGEST);
            state.last = now;
            state.moves.retain_mut(|moving| {
                let is_moving = moving.advance(seconds);
                match is_moving {
                    true => moving.draw(),
                    false => moving.end(),
                }
                is_moving
            });
            !state.moves.is_empty()
        });
        if is_moving == Some(true) {
            request_animation_frame(move || self.draw());
        }
    }
}

/// Not in something that is closed.
fn is_visible(list: &HtmlElement) -> bool {
    let fold = list.closest(".fold").ok().flatten();
    let parent = fold.and_then(|fold| fold.parent_element());
    parent.is_none_or(|parent| parent.class_list().contains("open"))
}
