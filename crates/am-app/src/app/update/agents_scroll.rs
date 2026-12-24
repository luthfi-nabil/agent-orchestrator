//! `Message::AgentsScroll` (M27 F6, owned by m27-fe2): keeps the panes of the Agents list in step.
use crate::agents_scroll::AgentsScrollMsg;
use crate::app::*;
use iced::Task;

impl App {
    pub(crate) fn update_agents_scroll(&mut self, msg: AgentsScrollMsg) -> Task<Message> {
        match msg {
            AgentsScrollMsg::Scrolled { x, y, .. } => self.agents_scroll.body_moved(x, y),
            AgentsScrollMsg::Names { y } => self.agents_scroll.names_moved(y),
            AgentsScrollMsg::Header { x } => self.agents_scroll.header_moved(x),
            AgentsScrollMsg::Hover(id) => {
                self.agents_scroll.hover = id;
                Task::none()
            }
        }
    }
}
