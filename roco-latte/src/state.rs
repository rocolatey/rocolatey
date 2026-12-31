use std::time::Duration;

use iced::Task;
use rocolatey_lib::roco::{get_choco_sources, local, remote, Feed, FeedType, Package};

/// Number of packages fetched per page.
pub const PAGE_SIZE: u32 = 30;
/// Animation speed (one tick every 40ms ≈ 25 fps).
pub const ANIMATION_INTERVAL: Duration = Duration::from_millis(40);

#[derive(Debug, Clone)]
pub enum Message {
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
pub struct State {
    pub sources: Vec<Feed>,
    pub selected_source: Option<usize>,
    pub packages: Option<Vec<Package>>,
    /// All matching local packages for the current search, used for paging.
    pub local_packages: Option<Vec<Package>>,
    pub current_package: Option<Package>,
    pub search_input: String,
    pub searching: bool,
    pub search_generation: u64,
    pub search_handle: Option<iced::task::Handle>,
    pub animation: usize,
    pub status: Option<String>,
    pub page: usize,
    pub has_more: bool,
}

pub fn new() -> State {
    let sources = match get_choco_sources() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("Failed to get choco sources: {}", e);
            Vec::new()
        }
    };
    let local_feed = Feed {
        name: "local".into(),
        ..Feed::default()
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

pub fn update(state: &mut State, message: Message) -> Task<Message> {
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

    println!(
        "Searching for packages matching: {} (page {})",
        filter,
        page + 1
    );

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
    feed.evaluate_feed_type()
        .await
        .map_err(|e| format!("Failed to evaluate feed '{}': {}", feed.name, e))?;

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
            packages.sort_by_key(|a| a.id.to_lowercase());
            Ok(packages)
        }
        Err(e) => Err(format!("Failed to get remote packages: {}", e)),
    }
}
