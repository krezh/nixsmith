use js_sys::Array;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{Element, ResizeObserver};

/// Ends when it is dropped.
struct Watch {
    observer: ResizeObserver,
    _changed: Closure<dyn FnMut(Array)>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

/// Calls `changed` with an element once it is on the page, and whenever its size changes.
pub fn on_resize(
    element: impl Fn() -> Option<Element> + 'static,
    changed: impl Fn(&Element) + Clone + 'static,
) {
    Effect::new(move |previous: Option<Option<Watch>>| {
        drop(previous);
        let element = element()?;
        let changed = {
            let (element, changed) = (element.clone(), changed.clone());
            Closure::<dyn FnMut(Array)>::new(move |_| changed(&element))
        };
        let observer = ResizeObserver::new(changed.as_ref().unchecked_ref()).ok()?;
        observer.observe(&element);
        Some(Watch {
            observer,
            _changed: changed,
        })
    });
}
