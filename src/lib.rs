//! In-process API for observing the HID input of supported Stream Deck models.

pub mod asset_links;
pub mod binding_editor;
pub mod binding_icons;
pub mod button_text;
pub mod config_bundle;
pub mod desktop_actions;
pub mod device_control;
pub mod device_model;
pub mod device_roots;
pub mod event_api;
pub mod features;
pub mod focus_profile;
pub mod image_output;
pub mod info;
pub mod info_render;
pub mod key_hold;
pub mod key_hold_editor;
pub mod keyboard;
pub mod layers;
pub mod local_artwork;
pub mod obs;
pub mod organization;
mod pixels;
pub mod plugins;
pub mod preview_layout;
pub mod protocol;
pub mod virtual_deck;
pub mod window_float;

pub mod app_focus;
#[cfg(test)]
mod feature_persistence_tests;
#[cfg(test)]
mod key_hold_tests;
#[cfg(test)]
mod multi_action_hardening_tests;
#[cfg(test)]
mod multi_action_tests;
#[cfg(test)]
mod touchscreen_navigation_tests;
#[cfg(test)]
mod touchscreen_tests;
