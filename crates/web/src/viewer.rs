use leptos::prelude::*;
use leptos::task::spawn_local;
use nixsmith_core::views::Me;

use crate::api;

/// Who looks at the page. Nothing until the server has answered.
#[derive(Clone, Copy)]
pub struct Viewer(RwSignal<Option<Me>>);

impl Viewer {
    pub fn load() -> Self {
        let viewer = Self(RwSignal::new(None));
        spawn_local(async move {
            let nobody = Me {
                name: None,
                may_act: false,
            };
            viewer.0.set(Some(api::read("me").await.unwrap_or(nobody)));
        });
        viewer
    }

    pub fn get(self) -> Option<Me> {
        self.0.get()
    }

    pub fn may_act(self) -> bool {
        self.0.with(|me| me.as_ref().is_some_and(|me| me.may_act))
    }

    pub fn is_anonymous(self) -> bool {
        let is_anonymous = |me: &Me| me.name.is_none();
        self.0.with(|me| me.as_ref().is_some_and(is_anonymous))
    }
}

pub fn use_viewer() -> Viewer {
    expect_context()
}
