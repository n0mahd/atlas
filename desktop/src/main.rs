//! The `mixtape-desktop` binary; everything is in the library.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    mixtape_desktop::app::run();
}
