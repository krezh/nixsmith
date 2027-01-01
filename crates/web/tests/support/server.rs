use std::collections::HashMap;
use std::convert::Infallible;
use std::path::Path as FilePath;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream;
use nixsmith_core::views::{BuildPage, BuildState, StartBuild, StepLines};
use serde::Serialize;
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::time::timeout;
use tower_http::services::{ServeDir, ServeFile};

use super::sample;
use super::world::World;

/// Has the same addresses and types as the real API, but its answers are made up.
#[derive(Clone)]
pub struct Server {
    pub url: String,
    world: Arc<watch::Sender<World>>,
    /// What the pages asked for, such as `cancel 5`.
    asked: Arc<watch::Sender<Vec<String>>>,
}

type Options = Query<HashMap<String, String>>;

impl Server {
    pub async fn start(address: &str, world: World) -> Self {
        let listener = TcpListener::bind(address).await.unwrap();
        let server = Self {
            url: format!("http://{}", listener.local_addr().unwrap()),
            world: Arc::new(watch::channel(world).0),
            asked: Arc::new(watch::channel(Vec::new()).0),
        };
        let directory = std::env::var("WEB_DIR").expect("WEB_DIR, with the built web UI");
        let page = FilePath::new(&directory).join("index.html");
        assert!(page.exists(), "run `trunk build` in crates/web first");
        let api = Router::new()
            .route("/me", get(me))
            .route("/repos", get(repos))
            .route("/repos/events", get(repos_live))
            .route("/caches", get(caches))
            .route("/builds", get(builds).post(start))
            .route("/builds/events", get(builds_live))
            .route("/builds/{id}", get(build))
            .route("/builds/{id}/events", get(build_live))
            .route("/builds/{id}/derivations", get(derivations))
            .route("/builds/{id}/derivations/events", get(derivations_live))
            .route("/builds/{id}/logs/events", get(running_logs))
            .route("/builds/{id}/logs/{name}", get(log))
            .route("/builds/{id}/{action}", post(act));
        let router = Router::new()
            .nest("/api/v1", api)
            .route("/auth/login", get(login))
            .route("/auth/logout", post(logout))
            .route("/show/{world}", get(show))
            .fallback_service(ServeDir::new(&directory).fallback(ServeFile::new(page)))
            .with_state(server.clone());
        tokio::spawn(async move { axum::serve(listener, router).await });
        server
    }

    /// Open pages hear of it at once.
    pub fn change(&self, change: impl FnOnce(&mut World)) {
        self.world.send_modify(change);
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    /// Waits until a page asks for this.
    pub async fn was_asked(&self, what: &str) {
        let mut asked = self.asked.subscribe();
        let asked = asked.wait_for(|asked| asked.iter().any(|found| found == what));
        let asked = timeout(Duration::from_secs(10), asked).await;
        asked.expect("nobody asked").unwrap();
    }

    fn ask(&self, what: String) {
        self.asked.send_modify(|asked| asked.push(what));
    }

    fn answer<T: Serialize>(&self, found: impl Fn(&World) -> Option<T>) -> Response {
        let world = self.world.borrow();
        match found(&world) {
            _ if world.is_broken => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
            Some(found) => Json(found).into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        }
    }

    /// Sends it now, and again whenever it changes.
    fn live<T: Serialize>(&self, found: impl Fn(&World) -> Option<T> + Send + 'static) -> Response {
        let read = move |world: &World| -> Option<Value> {
            let found = found(world).filter(|_| !world.is_broken)?;
            Some(serde_json::to_value(found).unwrap())
        };
        if read(&self.world.borrow()).is_none() {
            return StatusCode::NOT_FOUND.into_response();
        }
        let start = (self.world.subscribe(), read, None);
        let events = stream::unfold(start, |(mut world, read, shown)| async move {
            loop {
                let now = read(&world.borrow_and_update())?;
                if shown.as_ref() != Some(&now) {
                    let event = Event::default().event("page").json_data(&now).unwrap();
                    return Some((Ok::<_, Infallible>(event), (world, read, Some(now))));
                }
                world.changed().await.ok()?;
            }
        });
        Sse::new(events).into_response()
    }
}

async fn me(State(server): State<Server>) -> Response {
    server.answer(|world| Some(world.me.clone()))
}

async fn repos(State(server): State<Server>) -> Response {
    server.answer(|world| Some(world.repos.clone()))
}

async fn repos_live(State(server): State<Server>) -> Response {
    server.live(|world| Some(world.repos.clone()))
}

async fn caches(State(server): State<Server>) -> Response {
    server.answer(|world| Some(world.caches.clone()))
}

const PAGE: usize = 8;

/// The real server searches better, but in the same way.
fn list(world: &World, options: &HashMap<String, String>) -> BuildPage {
    let option = |name: &str| options.get(name).filter(|value| !value.is_empty());
    let mut builds = world.builds.clone();
    if let Some(states) = option("state") {
        let name = |state: BuildState| serde_json::to_value(state).unwrap();
        builds.retain(|build| states.split(',').any(|state| name(build.state) == state));
    }
    if let Some(search) = option("search") {
        let search = search.to_lowercase();
        builds.retain(|build| {
            let refs = build.refs.iter().map(|found| found.name.clone());
            let mut texts = refs
                .chain([build.commit.clone()])
                .chain(build.title.clone());
            texts.any(|text| text.to_lowercase().contains(&search))
        });
    }
    if let Some(before) = option("before") {
        let before: i64 = before.parse().unwrap();
        builds.retain(|build| build.id < before);
    }
    let has_more = builds.len() > PAGE;
    builds.truncate(PAGE);
    let next = builds.last().map(|build| build.id).filter(|_| has_more);
    BuildPage { builds, next }
}

async fn builds(State(server): State<Server>, Query(options): Options) -> Response {
    if !options.contains_key("before") {
        return server.answer(|world| Some(list(world, &options)));
    }
    server.ask("older".into());
    let mut world = server.world.subscribe();
    world.wait_for(|world| !world.holds_older).await.unwrap();
    server.ask("older answered".into());
    server.answer(|world| Some(list(world, &options)))
}

async fn builds_live(State(server): State<Server>, Query(options): Options) -> Response {
    server.live(move |world| Some(list(world, &options)))
}

async fn build(State(server): State<Server>, Path(id): Path<i64>) -> Response {
    server.answer(|world| world.details.get(&id).cloned())
}

async fn build_live(State(server): State<Server>, Path(id): Path<i64>) -> Response {
    server.live(move |world| world.details.get(&id).cloned())
}

async fn derivations(State(server): State<Server>, Path(id): Path<i64>) -> Response {
    server.answer(|world| world.details.get(&id).map(|_| world.derivations.clone()))
}

async fn derivations_live(State(server): State<Server>, Path(id): Path<i64>) -> Response {
    server.live(move |world| world.details.get(&id).map(|_| world.derivations.clone()))
}

async fn log(
    State(server): State<Server>,
    Path((_, name)): Path<(i64, String)>,
    Query(options): Options,
) -> Response {
    let log = server.world.borrow().logs.get(&name).cloned();
    let log = log.unwrap_or_default();
    if let Some(last) = options.get("last") {
        let text = log.text();
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(last.parse().unwrap());
        return lines[start..].join("\n").into_response();
    }
    if !options.contains_key("follow") {
        return log.text().into_response();
    }
    server.ask(format!("follow {name}"));
    let start = (server.world.subscribe(), name, 0, false);
    let events = stream::unfold(start, |(mut world, name, sent, is_over)| async move {
        loop {
            if is_over {
                return None;
            }
            let log = world.borrow_and_update().logs.get(&name).cloned();
            let log = log.unwrap_or_default();
            if let Some(part) = log.parts.get(sent) {
                let event = Event::default().event("lines").json_data(part).unwrap();
                return Some((Ok::<_, Infallible>(event), (world, name, sent + 1, false)));
            }
            if log.is_over {
                let event = Event::default().event("end").data("{}");
                return Some((Ok(event), (world, name, sent, true)));
            }
            world.changed().await.ok()?;
        }
    });
    Sse::new(events).into_response()
}

/// The logs that are not over yet, and the rest of those that end while someone looks.
async fn running_logs(State(server): State<Server>) -> Response {
    server.ask("follow the build".into());
    let over = {
        let world = server.world.borrow();
        let logs = world.logs.iter().filter(|(_, log)| log.is_over);
        logs.map(|(name, log)| (name.clone(), log.parts.len()))
            .collect::<HashMap<String, usize>>()
    };
    let start = (server.world.subscribe(), over);
    let events = stream::unfold(start, |(mut world, mut sent)| async move {
        loop {
            let next = world
                .borrow_and_update()
                .logs
                .iter()
                .find_map(|(name, log)| {
                    let part = log.parts.get(sent.get(name).copied().unwrap_or(0))?;
                    Some(StepLines {
                        log: name.clone(),
                        text: part.text.clone(),
                        is_start: part.is_start,
                    })
                });
            if let Some(lines) = next {
                *sent.entry(lines.log.clone()).or_default() += 1;
                let event = Event::default().event("lines").json_data(lines).unwrap();
                return Some((Ok::<_, Infallible>(event), (world, sent)));
            }
            world.changed().await.ok()?;
        }
    });
    Sse::new(events).into_response()
}

async fn start(State(server): State<Server>, Json(start): Json<StartBuild>) -> Response {
    server.ask(format!("start {} {}", start.repo, start.reference));
    if start.reference == "gone" {
        let reason = "there is no branch or commit gone\n";
        return (StatusCode::BAD_REQUEST, reason).into_response();
    }
    server.answer(|world| world.builds.first().cloned())
}

async fn act(State(server): State<Server>, Path((id, action)): Path<(i64, String)>) -> Response {
    server.ask(format!("{action} {id}"));
    server.change(|world| {
        if let Some(details) = world.details.get_mut(&id) {
            details.build.state = match action.as_str() {
                "cancel" => BuildState::Cancelled,
                _ => BuildState::Building,
            };
            details.build.reason = Some("Cancelled by alex".into());
        }
    });
    server.answer(|world| Some(world.details.get(&id)?.build.clone()))
}

async fn login(State(server): State<Server>, Query(options): Options) -> Redirect {
    server.change(|world| world.me = sample::alex());
    Redirect::to(options.get("to").map_or("/", String::as_str))
}

async fn logout(State(server): State<Server>) -> Redirect {
    server.change(|world| world.me = sample::nobody());
    Redirect::to("/")
}

/// Switches to another world, to look at it by hand.
async fn show(
    State(server): State<Server>,
    Path(name): Path<String>,
    Query(to): Options,
) -> Redirect {
    server.change(|world| *world = sample::named(&name));
    Redirect::to(to.get("to").map_or("/", String::as_str))
}
