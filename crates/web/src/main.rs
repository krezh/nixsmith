//! Nixsmith's web UI. It runs in the browser on top of the API.

mod api;
mod app;
mod arrange;
mod clock;
mod connection;
mod day;
mod live;
mod log_text;
mod motion;
mod pages;
mod parts;
mod screen;
mod shown_state;
mod size;
mod spring;
mod tails;
mod viewer;

fn main() {
    leptos::mount::mount_to_body(app::App);
}
