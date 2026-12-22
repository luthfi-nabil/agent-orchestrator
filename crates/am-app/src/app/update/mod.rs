//! `App::update` split by area (architecture review item 3, M6-F00). Each file holds the arms for one area.

mod activity;
mod assist;
mod automations;
mod board;
mod chat;
pub(crate) use chat::open_link;
mod composer;
mod detail;
mod floor;
mod handoff;
mod media;
mod meeting;
pub(crate) use media::raw_key;
mod memory;
mod monitor;
mod moved_win;
mod nav;
mod popout;
mod prd;
mod queue;
mod settings;
mod shortcut;
mod terminal;
mod tick;
mod voice;
mod window;
mod workflow;
