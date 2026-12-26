use leptos::prelude::*;
use leptos_router::components::{Route, Router, Routes};
use leptos_router::path;

use crate::clock::Clock;
use crate::pages::{Build, Caches, EvaluationLog, Login, Logs, Repo, Repos};
use crate::parts::not_found;
use crate::screen::Screen;
use crate::viewer::Viewer;

#[component]
pub fn App() -> impl IntoView {
    provide_context(Clock::start());
    provide_context(Screen::watch());
    provide_context(Viewer::load());
    view! {
        <Router>
            <div id="app">
                <Routes fallback=not_found>
                    <Route path=path!("/") view=Repos />
                    <Route path=path!("/repos/:repo") view=Repo />
                    <Route path=path!("/builds/:build") view=Build />
                    <Route path=path!("/builds/:build/evaluation") view=EvaluationLog />
                    <Route path=path!("/builds/:build/logs") view=Logs />
                    <Route path=path!("/caches") view=Caches />
                    <Route path=path!("/login") view=Login />
                </Routes>
            </div>
        </Router>
    }
}
