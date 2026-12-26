//! Nixsmith's web UI. It runs in the browser on top of the API.

mod api;
mod app;
mod clock;
mod connection;
mod live;
mod pages;
mod parts;
mod screen;
mod shown_state;
mod viewer;

fn main() {
    leptos::mount::mount_to_body(app::App);
}
