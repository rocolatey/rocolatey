mod state;
mod view;

use iced::Theme;

use crate::state::{new, update, State};
use crate::view::{subscription, view};

fn theme(_: &State) -> Theme {
    Theme::Dracula
}

fn main() -> iced::Result {
    iced::application(new, update, view)
        .subscription(subscription)
        .theme(theme)
        .run()
}
