use leptos::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

/// The same width as in `narrow.css`.
const NARROW: &str = "(max-width: 820px)";

/// For what is so different on small screens that styles are not enough.
#[derive(Clone, Copy)]
pub struct Screen(ReadSignal<bool>);

impl Screen {
    pub fn watch() -> Self {
        let list = window().match_media(NARROW).ok().flatten();
        let (is_narrow, set_narrow) = signal(list.as_ref().is_some_and(|list| list.matches()));
        if let Some(list) = list {
            let changed = {
                let list = list.clone();
                Closure::<dyn Fn()>::new(move || set_narrow.set(list.matches()))
            };
            let function = changed.as_ref().unchecked_ref();
            list.add_event_listener_with_callback("change", function)
                .ok();
            // For as long as the page is open.
            changed.forget();
        }
        Self(is_narrow)
    }

    pub fn is_narrow(self) -> bool {
        self.0.get()
    }
}

pub fn use_screen() -> Screen {
    expect_context()
}
