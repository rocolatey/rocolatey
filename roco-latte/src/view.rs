use iced::widget::{button, canvas, column, container, row, scrollable, stack, text, text_input};
use iced::{keyboard, mouse, Center};
use iced::{
    Border, Color, Element, Fill, Length, Rectangle, Renderer, Subscription, Theme, Vector,
};

use crate::state::{Message, State, ANIMATION_INTERVAL};

/// Number of cells in the "nightrider"-style progress bar.
const PROGRESS_CELLS: usize = 48;

pub fn subscription(state: &State) -> Subscription<Message> {
    // "Esc" cancels a running search. Using `listen_with` (instead of
    // `keyboard::listen`) makes sure we see the key even when a widget has
    // already captured the event (e.g. the focused text input).
    let escape = iced::event::listen_with(|event, _status, _window| match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: keyboard::Key::Named(keyboard::key::Named::Escape),
            ..
        }) => Some(Message::CancelSearch),
        _ => None,
    });

    let animation = if state.searching {
        iced::time::every(ANIMATION_INTERVAL).map(|_| Message::Tick)
    } else {
        Subscription::none()
    };

    Subscription::batch([escape, animation])
}

pub fn view(state: &State) -> Element<'_, Message> {
    // build selectable sources_list
    let mut sources_list = column![];
    for (i, s) in state.sources.iter().enumerate() {
        let label = if state.selected_source == Some(i) {
            format!("[{}]", s.name)
        } else {
            format!(" {} ", s.name)
        };
        // button that sends SelectSource(i) when clicked
        sources_list = sources_list.push(
            button(text(label))
                .width(Length::Fill)
                .on_press(Message::SelectSource(i)),
        );
    }

    let mut packages_list = column![];
    if let Some(ref state_packages) = state.packages {
        if state_packages.is_empty() {
            packages_list = packages_list.push(text("No packages found."));
        } else {
            for pkg in state_packages.iter() {
                let label = format!("{} - {}", pkg.id, pkg.version);
                packages_list = packages_list.push(
                    button(text(label))
                        .width(Length::Fill)
                        .on_press(Message::SelectPackage(pkg.clone())),
                );
            }
        }
    } else {
        packages_list = packages_list.push(text("No packages loaded."));
    }

    let packagedetails = if let Some(ref pkg) = state.current_package {
        column![
            text(format!("Package ID: {}", pkg.id)),
            text(format!("Version: {}", pkg.version)),
        ]
    } else {
        column![text("Select a package to see details.")]
    };

    let left = scrollable(sources_list)
        .height(Length::Fill)
        .width(Length::Fixed(140.0));

    let search = text_input("Search packages...", &state.search_input)
        .on_input(Message::UpdateSearch)
        .on_submit(Message::Search(state.search_input.clone()))
        .padding(10)
        .width(Length::Fill);

    // While searching, show a spinning-circle overlay in the middle of the
    // package list.
    let packages_area: Element<'_, Message> = if state.searching {
        let list = scrollable(packages_list)
            .height(Length::Fill)
            .width(Length::Fill);

        stack([
            list.into(),
            container(search_overlay(state.animation))
                .width(Length::Fill)
                .height(Length::Fill)
                .center(Fill)
                .into(),
        ])
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
    } else {
        scrollable(packages_list)
            .height(Length::Fill)
            .width(Length::Fill)
            .into()
    };

    let status_line: Element<'_, Message> = if let Some(ref status) = state.status {
        text(status).size(12).into()
    } else if state.searching {
        text("Searching… (press Esc to cancel)").size(12).into()
    } else {
        text("").size(12).into()
    };

    let pagination: Element<'_, Message> = if state.packages.is_some() && !state.searching {
        let previous = button(text("← Previous"))
            .on_press_maybe((state.page > 0).then_some(Message::PreviousPage));
        let next =
            button(text("Next →")).on_press_maybe(state.has_more.then_some(Message::NextPage));

        row![previous, text(format!("Page {}", state.page + 1)), next,]
            .spacing(10)
            .align_y(Center)
            .into()
    } else {
        text("").size(12).into()
    };

    let right = column![
        search,
        progress_bar(state.animation, state.searching),
        status_line,
        pagination,
        packages_area,
        packagedetails.width(Length::Fill)
    ]
    .spacing(10);

    let layout = row![left, right].spacing(20);

    container(layout)
        .padding(10)
        .center_x(Fill)
        .center_y(Fill)
        .into()
}

/// A "nightrider"-style progress bar that is shown right below the search box.
fn progress_bar(animation: usize, active: bool) -> Element<'static, Message> {
    // Head position, bouncing from left to right and back.
    let head = if active {
        let span = 2 * (PROGRESS_CELLS - 1);
        let phase = (animation * 3) % span;
        if phase < PROGRESS_CELLS {
            phase
        } else {
            span - phase
        }
    } else {
        usize::MAX
    };

    let mut cells = row![].width(Length::Fill).height(Length::Fixed(4.0));

    for i in 0..PROGRESS_CELLS {
        let glow = if active {
            let distance = i.abs_diff(head);
            if distance < 7 {
                1.0 - distance as f32 / 7.0
            } else {
                0.0
            }
        } else {
            0.0
        };

        cells = cells.push(
            container("")
                .width(Length::Fill)
                .height(Length::Fixed(4.0))
                .style(move |theme: &Theme| {
                    let palette = theme.extended_palette();
                    let track = palette.background.strong.color;
                    let accent = palette.primary.base.color;

                    container::Style {
                        background: Some(mix(track, accent, glow * glow).into()),
                        ..Default::default()
                    }
                }),
        );
    }

    container(cells)
        .width(Length::Fill)
        .height(Length::Fixed(4.0))
        .clip(true)
        .style(|theme: &Theme| container::Style {
            background: Some(theme.extended_palette().background.base.color.into()),
            border: Border {
                radius: 2.0.into(),
                ..Default::default()
            },
            ..Default::default()
        })
        .into()
}

/// A centered card with a spinning circle and a hint on how to cancel.
fn search_overlay(animation: usize) -> Element<'static, Message> {
    let spinner: canvas::Canvas<Spinner, Message> = canvas(Spinner {
        rotation: animation as f32 * 0.15,
    });

    container(
        column![
            spinner
                .width(Length::Fixed(44.0))
                .height(Length::Fixed(44.0)),
            text("Searching…").size(15),
            text("Press Esc to cancel").size(11),
        ]
        .spacing(8)
        .align_x(Center),
    )
    .padding(16)
    .style(|theme: &Theme| {
        let palette = theme.extended_palette();

        container::Style {
            background: Some(palette.background.weak.color.into()),
            border: Border {
                radius: 12.0.into(),
                width: 1.0,
                color: palette.background.strong.color,
            },
            ..Default::default()
        }
    })
    .into()
}

/// A rotating "comet" of dots, i.e. a spinning-circle loading indicator.
struct Spinner {
    rotation: f32,
}

impl canvas::Program<Message> for Spinner {
    type State = ();

    fn draw(
        &self,
        _state: &Self::State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        const DOTS: usize = 10;

        let accent = theme.extended_palette().primary.base.color;
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = (bounds.width.min(bounds.height) / 2.0 - 2.0).max(1.0);

        for i in 0..DOTS {
            let progress = i as f32 / DOTS as f32;
            let angle = self.rotation + progress * std::f32::consts::TAU;
            let position = center + Vector::new(angle.cos() * radius, angle.sin() * radius);

            let color = Color {
                a: 0.15 + 0.85 * progress * progress,
                ..accent
            };
            let dot_radius = 1.5 + 1.5 * progress;

            frame.fill(&canvas::Path::circle(position, dot_radius), color);
        }

        vec![frame.into_geometry()]
    }
}

fn mix(start: Color, end: Color, amount: f32) -> Color {
    let amount = amount.clamp(0.0, 1.0);

    Color {
        r: start.r + (end.r - start.r) * amount,
        g: start.g + (end.g - start.g) * amount,
        b: start.b + (end.b - start.b) * amount,
        a: start.a + (end.a - start.a) * amount,
    }
}
