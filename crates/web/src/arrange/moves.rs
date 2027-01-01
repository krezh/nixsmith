use web_sys::HtmlElement;

use super::place::{Item, Place, items, rest};
use super::roll::roll;
use crate::spring::Spring;

/// A list as it was before a change.
pub struct Before {
    pub list: HtmlElement,
    pub height: Spring,
    pub items: Vec<Item>,
}

/// A list whose items are on their way. They are taken out of the layout until they are there.
pub struct Move {
    pub list: HtmlElement,
    pub height: Spring,
    final_height: f64,
    items: Vec<Moving>,
}

struct Moving {
    element: HtmlElement,
    place: Place,
    goal: [f64; 4],
}

impl Move {
    /// Nothing if all of them are where they should be.
    pub fn start(before: Before) -> Option<Self> {
        let Before {
            list,
            height,
            items: old,
        } = before;
        let now = items(&list);
        clean(&list, &now);
        let goals: Vec<[i32; 4]> = now.iter().map(rest).collect();
        let final_height = f64::from(list.offset_height());
        let rolls = list.get_attribute("data-arranged").as_deref() == Some("rolls");
        let (mut moving, mut shown) = (Vec::new(), Vec::new());
        for (index, (element, goal)) in now.iter().zip(goals).enumerate() {
            let was = old.iter().find(|item| item.element == *element);
            // It takes the place of one that is gone.
            let gone = old
                .get(index)
                .filter(|item| rolls && was.is_none() && !now.contains(&item.element));
            if let Some(gone) = gone {
                roll(&list, gone, element);
            }
            let place = was.or(gone).map(|item| item.place);
            moving.push(Moving {
                element: element.clone(),
                place: place.unwrap_or(goal.map(Spring::resting)),
                goal: goal.map(f64::from),
            });
            shown.push((was, goal));
        }
        let mut next = Self {
            list,
            height,
            final_height,
            items: moving,
        };
        if !next.advance(0.0) {
            return None;
        }
        next.list.set_attribute("data-moving", "").ok();
        for (item, (was, goal)) in next.items.iter().zip(shown) {
            let element = &item.element;
            let is_open = element.class_list().contains("open");
            let was_open = was.map_or(is_open, |was| was.is_open);
            if was_open != is_open {
                element.set_attribute("data-front", "").ok();
            }
            let is_shut = was_open && !is_open;
            if is_shut {
                element.set_attribute("data-shut", "").ok();
            }
            let log_width = was.filter(|_| is_shut).map_or(goal[2], |was| was.log_width);
            let log_width = format!("{log_width}px");
            element.style().set_property("--log-width", &log_width).ok();
        }
        next.draw();
        Some(next)
    }

    pub fn place(&self, element: &HtmlElement) -> Option<Place> {
        let found = self.items.iter().find(|item| item.element == *element);
        found.map(|item| item.place)
    }

    /// Says whether something is still on its way.
    pub fn advance(&mut self, seconds: f64) -> bool {
        let mut is_moving = self.height.advance(self.final_height, seconds);
        for item in &mut self.items {
            for (at, goal) in item.place.iter_mut().zip(item.goal) {
                is_moving |= at.advance(goal, seconds);
            }
        }
        is_moving
    }

    pub fn draw(&self) {
        let set = |element: &HtmlElement, name: &str, value: String| {
            element.style().set_property(name, &value).ok();
        };
        for item in &self.items {
            let [left, top, width, height] = item.place.map(|spring| spring.at);
            let element = &item.element;
            set(element, "transform", format!("translate({left}px,{top}px)"));
            set(element, "width", format!("{width}px"));
            set(element, "height", format!("{height}px"));
        }
        set(&self.list, "height", format!("{}px", self.height.at));
    }

    /// Gives everything back to the layout.
    pub fn end(&self) {
        clean(&self.list, &items(&self.list));
    }
}

fn clean(list: &HtmlElement, items: &[HtmlElement]) {
    for name in ["style", "data-moving"] {
        list.remove_attribute(name).ok();
    }
    for item in items {
        for name in ["style", "data-front", "data-shut"] {
            item.remove_attribute(name).ok();
        }
    }
}
