#![feature(write_all_vectored)]

use iced::{Center, Font, Pixels};
use iced::widget::{Column, button, column, text};

mod application;
mod usb;

#[tokio::main]
pub async fn main() -> iced::Result {
    iced::application(Slate::default, Slate::update, Slate::view)
        .window(iced::window::Settings {
            size: (1280, 720).into(),
            resizable: false,
            ..Default::default()
        })
        .run()
}

#[derive(Default)]
struct Slate {
    value: i64,
}

#[derive(Debug, Clone, Copy)]
enum Message {
    Increment,
    Decrement,
}

impl Slate {
    fn update(&mut self, message: Message) {
        match message {
            Message::Increment => {
                self.value += 1;
            }
            Message::Decrement => {
                self.value -= 1;
            }
        }
    }

    fn view(&self) -> Column<'_, Message> {
        column![
            button("Increment").on_press(Message::Increment),
            text(self.value).size(50),
            button("Decrement").on_press(Message::Decrement)
        ]
        .padding(20)
        .align_x(Center)
    }
}
