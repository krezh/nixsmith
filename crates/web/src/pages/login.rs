use leptos::prelude::*;
use leptos_router::hooks::use_query_map;

use crate::api::escape;
use crate::parts::set_title;
use crate::viewer::use_viewer;

const LINES: [&str; 5] = [
    "M60 -20V900",
    "M60 90l90 90h500",
    "M60 230l90 90h500",
    "M60 370l90 90h500",
    "M60 510l90 90h500",
];
const STOPS: [(i32, i32); 4] = [(230, 180), (315, 320), (400, 460), (485, 600)];

struct Text {
    title: &'static str,
    text: &'static str,
    button: &'static str,
}

/// Logging in and out, and why a login did not work.
#[component]
pub fn Login() -> impl IntoView {
    set_title(|| "Log in".into());
    let viewer = use_viewer();
    let query = use_query_map();
    let is_leaving = RwSignal::new(false);
    let content = move || {
        let problem = query.read().get("problem");
        let me = viewer.get();
        let is_in = me.as_ref().is_some_and(|me| me.name.is_some());
        let text = match problem.as_deref().filter(|_| !is_in) {
            _ if is_leaving.get() || me.is_none() => None,
            Some(problem) => Some(problem_text(problem)),
            None if is_in => Some(Text {
                title: "Log out?",
                text: "You stay logged in for 12 hours after your last login.",
                button: "Log out",
            }),
            None => Some(Text {
                title: "Log in",
                text: "Builds and logs of private repos are only visible after login.",
                button: "Log in with SSO",
            }),
        };
        let back = if is_in { "Back" } else { "See public repos" };
        let to = query.read().get("to").unwrap_or_else(|| "/".into());
        view! {
            {match text {
                None => waiting().into_any(),
                Some(text) => {
                    view! {
                        <h1>{text.title}</h1>
                        <p class="soft">{text.text}</p>
                        <div class="acts">
                            {button(is_in, text.button, &to, is_leaving)}
                            <a class="btn line" href="/">{back}</a>
                        </div>
                    }
                        .into_any()
                }
            }}
        }
    };
    let lines = LINES.map(|line| {
        view! {
            <path d=line fill="none" stroke="#fff" stroke-width="22" stroke-linejoin="round" />
        }
    });
    let stops = STOPS.map(|(x, y)| {
        view! { <circle cx=x cy=y r="24" fill="#0a5cff" stroke="#fff" stroke-width="14" /> }
    });
    view! {
        <div class="login">
            <div class="l">
                <svg preserveAspectRatio="xMinYMin slice" viewBox="0 0 600 760" aria-hidden="true">
                    {lines.to_vec()}
                    {stops.to_vec()}
                </svg>
            </div>
            <div class="r">
                <p class="name">"Nixsmith"</p>
                {content}
            </div>
        </div>
    }
}

fn waiting() -> impl IntoView {
    view! {
        <h1>"One moment"</h1>
        <p class="soft">"You are being sent to the login page."</p>
        <div class="acts">
            <div class="sk" style="width:170px;height:44px"></div>
        </div>
    }
}

/// Both lead away from this page, so the browser has to load them itself.
fn button(is_in: bool, text: &'static str, to: &str, is_leaving: RwSignal<bool>) -> impl IntoView {
    if is_in {
        return view! {
            <form method="post" action="/auth/logout">
                <button class="btn">{text}</button>
            </form>
        }
        .into_any();
    }
    let login = format!("/auth/login?to={}", escape(to));
    view! {
        <a class="btn" rel="external" href=login on:click=move |_| is_leaving.set(true)>
            {text}
        </a>
    }
    .into_any()
}

fn problem_text(problem: &str) -> Text {
    let (text, button) = match problem {
        "expired" => (
            "The login expired before it was finished. Nothing was changed.",
            "Log in again",
        ),
        "refused" => (
            "The login page refused it. Nothing was changed.",
            "Log in again",
        ),
        "not-set-up" => (
            "No login is set up on this server. Only public repos are visible.",
            "Try again",
        ),
        _ => (
            "The login page does not answer. Nothing was changed.",
            "Try again",
        ),
    };
    Text {
        title: "Login did not work",
        text,
        button,
    }
}
