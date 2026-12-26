use std::cell::{Cell, RefCell};
use std::ops::ControlFlow;
use std::rc::{Rc, Weak};

use gloo_timers::callback::Timeout;
use leptos::prelude::document;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{EventSource, MessageEvent};

/// How long to wait after an error, in milliseconds.
const RETRY: u32 = 5000;

/// What comes from the server.
pub enum Received {
    Open,
    Event(&'static str, String),
    /// The server ended it or cannot be reached. It is tried again.
    Lost,
    /// Now it is tried again.
    Retry,
}

/// Follows server-sent events until it is dropped, or until the answer to one is to stop.
/// Browsers connect again by themselves, but not after an error of the server, so that is done
/// here.
///
/// A page that nobody sees has no connection. Browsers allow six to one server over HTTP/1.1, for
/// all tabs together, and pages that are kept for the back button count too.
pub struct Connection {
    inner: Rc<Inner>,
    on_visible: Closure<dyn Fn()>,
}

const VISIBLE: &str = "visibilitychange";

struct Inner {
    is_over: Cell<bool>,
    url: String,
    events: &'static [&'static str],
    on_received: Box<dyn Fn(Received) -> ControlFlow<()>>,
    source: RefCell<Option<Source>>,
    retry: RefCell<Option<Timeout>>,
}

struct Source {
    source: EventSource,
    /// The browser calls them for as long as the source is open.
    _on_event: Vec<Closure<dyn Fn(MessageEvent)>>,
    _on_change: [Closure<dyn Fn()>; 2],
}

impl Connection {
    pub fn open(
        url: String,
        events: &'static [&'static str],
        on_received: impl Fn(Received) -> ControlFlow<()> + 'static,
    ) -> Self {
        let inner = Rc::new(Inner {
            is_over: Cell::new(false),
            url,
            events,
            on_received: Box::new(on_received),
            source: RefCell::default(),
            retry: RefCell::default(),
        });
        connect(&inner);
        let on_visible = {
            let inner = Rc::downgrade(&inner);
            Closure::<dyn Fn()>::new(move || {
                if let Some(inner) = inner.upgrade() {
                    inner.retry.take();
                    inner.source.take();
                    connect(&inner);
                }
            })
        };
        let function = on_visible.as_ref().unchecked_ref();
        document()
            .add_event_listener_with_callback(VISIBLE, function)
            .ok();
        Self { inner, on_visible }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let function = self.on_visible.as_ref().unchecked_ref();
        document()
            .remove_event_listener_with_callback(VISIBLE, function)
            .ok();
        self.inner.retry.take();
        self.inner.source.take();
    }
}

fn connect(inner: &Rc<Inner>) {
    if inner.is_over.get() || document().hidden() {
        return;
    }
    let Ok(source) = EventSource::new(&inner.url) else {
        return;
    };
    let weak = Rc::downgrade(inner);
    let on_event = inner.events.iter().map(|name| {
        let weak = weak.clone();
        let handler = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            let text = event.data().as_string().unwrap_or_default();
            let _ = send(&weak, Received::Event(name, text));
        });
        let function = handler.as_ref().unchecked_ref();
        source.add_event_listener_with_callback(name, function).ok();
        handler
    });
    let on_event = on_event.collect();
    let on_open = {
        let weak = weak.clone();
        Closure::<dyn Fn()>::new(move || {
            let _ = send(&weak, Received::Open);
        })
    };
    source.set_onopen(Some(on_open.as_ref().unchecked_ref()));
    let on_error = {
        let source = source.clone();
        Closure::<dyn Fn()>::new(move || {
            if source.ready_state() == EventSource::CLOSED {
                retry_later(&weak);
            }
            let _ = send(&weak, Received::Lost);
        })
    };
    source.set_onerror(Some(on_error.as_ref().unchecked_ref()));
    inner.source.replace(Some(Source {
        source,
        _on_event: on_event,
        _on_change: [on_open, on_error],
    }));
}

fn retry_later(inner: &Weak<Inner>) {
    let Some(strong) = inner.upgrade() else {
        return;
    };
    let inner = inner.clone();
    let retry = Timeout::new(RETRY, move || {
        if send(&inner, Received::Retry).is_continue()
            && let Some(inner) = inner.upgrade()
        {
            connect(&inner);
        }
    });
    strong.retry.replace(Some(retry));
}

fn send(inner: &Weak<Inner>, received: Received) -> ControlFlow<()> {
    let Some(inner) = inner.upgrade() else {
        return ControlFlow::Break(());
    };
    let answer = (inner.on_received)(received);
    if answer.is_break() {
        inner.is_over.set(true);
        if let Some(source) = &*inner.source.borrow() {
            source.source.close();
        }
    }
    answer
}

impl Drop for Source {
    fn drop(&mut self) {
        self.source.set_onopen(None);
        self.source.set_onerror(None);
        self.source.close();
    }
}
