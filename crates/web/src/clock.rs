use gloo_timers::callback::Interval;
use leptos::prelude::*;

/// The time now in seconds since 1970, for texts like `40 min ago`.
#[derive(Clone, Copy)]
pub struct Clock(ReadSignal<i64>);

impl Clock {
    pub fn start() -> Self {
        let (now, set_now) = signal(time());
        Interval::new(1000, move || set_now.set(time())).forget();
        Self(now)
    }

    /// For what only changes together with something else.
    pub fn now_once(self) -> i64 {
        self.0.get_untracked()
    }

    /// A text that changes with the time.
    pub fn text(self, text: impl Fn(i64) -> String + Send + Sync + 'static) -> Memo<String> {
        Memo::new(move |_| text(self.0.get()))
    }
}

fn time() -> i64 {
    (js_sys::Date::now() / 1000.0) as i64
}

pub fn use_clock() -> Clock {
    expect_context()
}
