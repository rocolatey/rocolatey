use std::time::Duration;

use iced::widget::{
    button, canvas, column, container, row, scrollable, stack, text, text_input,
};
use iced::{
    Border, Color, Element, Fill, Length, Rectangle, Renderer, Subscription, Task, Theme,
    Vector,
};
use iced::{mouse, Center, keyboard};
use rocolatey_lib::roco::{get_choco_sources, local, remote, Feed, FeedType, Package};

/// Number of cells in the "nightrider"-style progress bar.
const PROGRESS_CELLS: usize = 48;
/// Animation speed (one tick every 40ms ≈ 25 fps).
const ANIMATION_INTERVAL: Duration = Duration::from_millis(40);
/// Number of packages fetched per page.
const PAGE_SIZE: u32 = 30;

#[derive(Debug, Clone)]
enum Message {
    SelectSource(usize),
    SelectPackage(Package),
    UpdateSearch(String),
    Search(String),
    SearchFinished {
        generation: u64,
        page: usize,
        result: Result<Vec<Package>, String>,
    },
    CancelSearch,
    PreviousPage,
    NextPage,
    Tick,
}

#[derive(Default)]
struct State {
    sources: Vec<Feed>,
    selected_source: Option<usize>,
    packages: Option<Vec<Package>>,
    /// All matching local packages for the current search, used for paging.
    local_packages: Option<Vec<Package>>,
    current_package: Option<Package>,
    search_input: String,
    searching: bool,
    search_generation: u64,
    search_handle: Option<iced::task::Handle>,
    animation: usize,
    status: Option<String>,
    page: usize,
    has_more: bool,
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        Message::SelectSource(i) => {
            cancel_search(state);
            state.status = None;
            state.search_input.clear();
            state.selected_source = Some(i);
            state.page = 0;
            state.has_more = false;
            state.local_packages = None;

            let feed = &state.sources[i];
            if feed.name == "local" {
                match local::get_local_packages("") {
                    Ok((pkgs, _)) => {
                        state.local_packages = Some(pkgs);
                        show_local_page(state, 0);
                    }
                    Err(e) => {
                        eprintln!("Failed to get local packages: {}", e);
                        state.packages = None;
                    }
                }
            } else {
                state.packages = None;
            }

            Task::none()
        }
        Message::SelectPackage(pkg) => {
            state.current_package = Some(pkg);
            Task::none()
        }
        Message::UpdateSearch(s) => {
            // update search filter
            state.search_input = s;
            Task::none()
        }
        Message::Search(filter) => start_search(state, filter, 0),
        Message::SearchFinished {
            generation,
            page,
            result,
        } => {
            // Ignore results of searches that have been cancelled or superseded.
            if generation != state.search_generation {
                return Task::none();
            }

            state.searching = false;
            state.search_handle = None;

            match result {
                Ok(packages) => {
                    state.page = page;
                    state.has_more = packages.len() as u32 >= PAGE_SIZE;
                    state.status = Some(format!(
                        "{} packages found (page {}).",
                        packages.len(),
                        page + 1
                    ));
                    state.packages = Some(packages);
                }
                Err(e) => {
                    let msg = e.to_string();
                    eprintln!("{}", msg);
                    state.status = Some(msg);
                }
            }

            Task::none()
        }
        Message::CancelSearch => {
            if state.searching {
                println!("Search cancelled.");
                cancel_search_with_status(state, "Search cancelled.");
            }
            Task::none()
        }
        Message::PreviousPage => change_page(state, state.page.saturating_sub(1)),
        Message::NextPage => change_page(state, state.page + 1),
        Message::Tick => {
            state.animation = state.animation.wrapping_add(1);
            Task::none()
        }
    }
}

/// Aborts any search that is currently in progress.
///
/// Bumping the generation guarantees that results of the aborted task are
/// discarded even if they still arrive after the cancellation.
fn cancel_search(state: &mut State) {
    if let Some(handle) = state.search_handle.take() {
        handle.abort();
    }

    state.searching = false;
    state.search_generation = state.search_generation.wrapping_add(1);
}

fn cancel_search_with_status(state: &mut State, status: impl Into<String>) {
    cancel_search(state);
    state.status = Some(status.into());
}

fn start_search(state: &mut State, filter: String, page: usize) -> Task<Message> {
    state.search_input = filter.clone();

    let Some(index) = state.selected_source else {
        return Task::none();
    };

    // Abort a previous search (if any) and take a fresh generation id.
    cancel_search(state);
    let generation = state.search_generation;
    state.status = None;

    let feed = state.sources[index].clone();
    let is_local = index == 0;

    if !is_local && feed.disabled {
        state.status = Some(format!("Feed '{}' is disabled.", feed.name));
        return Task::none();
    }

    if is_local {
        if page == 0 || state.local_packages.is_none() {
            match local::get_local_packages(&filter) {
                Ok((pkgs, _)) => state.local_packages = Some(pkgs),
                Err(e) => {
                    let msg = format!("Failed to get local packages: {}", e);
                    eprintln!("{}", msg);
                    state.status = Some(msg);
                    return Task::none();
                }
            }
        }
        show_local_page(state, page);
        return Task::none();
    }

    println!("Searching for packages matching: {} (page {})", filter, page + 1);

    state.searching = true;
    state.animation = 0;

    let skip = (page as u32).saturating_mul(PAGE_SIZE);
    let task = Task::perform(
        search_packages(feed, filter, skip, PAGE_SIZE),
        move |result| Message::SearchFinished {
            generation,
            page,
            result,
        },
    );

    let (task, handle) = task.abortable();
    state.search_handle = Some(handle);

    task
}

/// Shows one page of the cached local search results.
fn show_local_page(state: &mut State, page: usize) {
    let total = state.local_packages.as_ref().map_or(0, Vec::len);
    let start = page.saturating_mul(PAGE_SIZE as usize);
    let page_packages: Vec<Package> = state
        .local_packages
        .as_ref()
        .map(|all| {
            all.iter()
                .skip(start)
                .take(PAGE_SIZE as usize)
                .cloned()
                .collect()
        })
        .unwrap_or_default();

    state.page = page;
    state.has_more = start + page_packages.len() < total;
    state.status = Some(format!(
        "{} packages found (page {}).",
        page_packages.len(),
        page + 1
    ));
    state.packages = Some(page_packages);
}

fn change_page(state: &mut State, page: usize) -> Task<Message> {
    if state.searching || state.packages.is_none() {
        return Task::none();
    }

    if state.selected_source == Some(0) && state.local_packages.is_some() {
        show_local_page(state, page);
        return Task::none();
    }

    if page == state.page || (page > state.page && !state.has_more) {
        return Task::none();
    }

    start_search(state, state.search_input.clone(), page)
}

async fn search_packages(
    feed: Feed,
    filter: String,
    skip: u32,
    take: u32,
) -> Result<Vec<Package>, String> {
    let search_terms: Vec<String> = filter
        .split_whitespace()
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect();

    if search_terms.is_empty() {
        return Err("Please enter a search term.".into());
    }

    // Feeds from `get_choco_sources` have `FeedType::Unknown`; they must be
    // evaluated before `find_latest_remote_packages_paged` can talk to them
    // (this also populates the NuGet V3 service index).
    let mut feed = feed;
    feed.evaluate_feed_type().await.map_err(|e| {
        format!("Failed to evaluate feed '{}': {}", feed.name, e)
    })?;

    if feed.feed_type == FeedType::LocalFileSystem {
        return Err(format!(
            "Feed '{}' is a local filesystem feed and cannot be searched remotely.",
            feed.name
        ));
    }

    let feeds = vec![feed];

    match remote::find_latest_remote_packages_paged(&search_terms, true, &feeds, false, skip, take)
        .await
    {
        Ok(map) => {
            let mut packages: Vec<Package> = map.into_values().collect();
            packages.sort_by(|a, b| a.id.to_lowercase().cmp(&b.id.to_lowercase()));
            Ok(packages)
        }
        Err(e) => Err(format!("Failed to get remote packages: {}", e)),
    }
}

fn subscription(state: &State) -> Subscription<Message> {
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

fn view(state: &State) -> Element<'_, Message> {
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
        let next = button(text("Next →"))
            .on_press_maybe(state.has_more.then_some(Message::NextPage));

        row![
            previous,
            text(format!("Page {}", state.page + 1)),
            next,
        ]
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
            spinner.width(Length::Fixed(44.0)).height(Length::Fixed(44.0)),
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
            let position =
                center + Vector::new(angle.cos() * radius, angle.sin() * radius);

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

fn new() -> State {
    let sources = match get_choco_sources() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed to get choco sources: {}", e);
            Vec::new()
        }
    };
    let local_feed = Feed {
        name: "local".into(),
        url: "".into(),
        credential: None,
        proxy: None,
        disabled: false,
        feed_type: FeedType::Unknown,
        service_index: None,
        certificate: None,
        bypass_proxy: false,
        self_service: false,
        admin_only: false,
        priority: 0,
    };

    let mut sources_with_local: Vec<Feed> = vec![local_feed];
    sources_with_local.extend(sources);

    let local_packages = match local::get_local_packages("") {
        Ok((pkgs, _)) => Some(pkgs),
        Err(e) => {
            eprintln!("Failed to get local packages: {}", e);
            None
        }
    };

    let mut state = State {
        sources: sources_with_local,
        selected_source: Some(0),
        packages: None,
        local_packages,
        current_package: None,
        search_input: String::new(),
        searching: false,
        search_generation: 0,
        search_handle: None,
        animation: 0,
        status: None,
        page: 0,
        has_more: false,
    };
    if state.local_packages.is_some() {
        show_local_page(&mut state, 0);
        state.status = None;
    }

    state
}

fn theme(_: &State) -> Theme {
    Theme::Dracula
}

fn main() -> iced::Result {
    iced::application(new, update, view)
        .subscription(subscription)
        .theme(theme)
        .run()
}
