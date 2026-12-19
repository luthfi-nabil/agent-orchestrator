//! Window state (milestone 9, H6e): polled every 3 seconds and written to `window.json` when it
//! changed. A maximised window keeps the size and place it had before it was maximised.

use iced::Task;

use crate::app::*;
use crate::screens;
use crate::winstate;

impl App {
    pub(crate) fn update_window(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::WinMaximized(max) => {
                let changed = self.win.maximized != max;
                self.win.maximized = max;
                if max {
                    if changed {
                        self.save_window();
                    }
                    return Task::none();
                }
                // Normal window: read the position, then save it with the size.
                return match self.main_win {
                    Some(main) => iced::window::position(main).map(Message::WinPosition),
                    None => Task::none(),
                };
            }
            Message::WinPosition(pos) => {
                let mut next = self.win;
                next.w = self.win_size.width;
                next.h = self.win_size.height;
                if let Some(p) = pos {
                    next.x = Some(p.x);
                    next.y = Some(p.y);
                }
                if next != self.win || self.win_dirty() {
                    self.win = next;
                    self.save_window();
                }
            }
            Message::OpenAbout => {
                self.about_note = None;
                self.modal = Some(Modal::About);
                self.term_focused = false;
            }
            Message::OpenDataFolder(i) => {
                self.about_note = screens::about::data_folders(self)
                    .get(i)
                    .and_then(|(_, p)| {
                        let res = if cfg!(test) || std::env::var_os("AM_DEMO").is_some() {
                            screens::about::open_folder_with(p, &|_| Ok(()))
                        } else {
                            screens::about::open_folder(p)
                        };
                        res.err()
                    });
            }
            _ => {}
        }
        Task::none()
    }

    /// The file does not exist yet (first run): write it once.
    fn win_dirty(&self) -> bool {
        !winstate::default_path().exists()
    }

    fn save_window(&self) {
        if let Err(e) = winstate::save(&winstate::default_path(), &self.win) {
            eprintln!("cannot save the window state: {e}");
        }
    }
}
