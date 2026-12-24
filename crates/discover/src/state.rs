use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use jiff::Timestamp;
use jiff::civil::Date;
use moka::future::Cache;
use zayden_app::state::AppState;
use zayden_core::Capabilities;
use zayden_graphics::Renderer;

use crate::chess::{self, DailyPuzzle};
use crate::error::{DiscoverError, FetchError, Result};
use crate::freegames::{self, EpicGame, EpicOffers, Giveaway, Store};
use crate::{board_svg, fetch};

const HOUR: u64 = 3600;
const BLOCK_SECONDS: i64 = 60;

pub struct DiscoverState {
    app: OnceLock<Arc<AppState>>,
    caps: OnceLock<Arc<Capabilities>>,
    /// By UTC day, so yesterday's puzzle is never posted as today's.
    chess_daily: Cache<Date, Arc<DailyPuzzle>>,
    chess_by_id: Cache<String, Arc<DailyPuzzle>>,
    chess_png: Cache<String, Arc<[u8]>>,
    chess_blocked_until: AtomicI64,
    gamerpower: Cache<String, Arc<[Giveaway]>>,
    epic: Cache<(), Arc<[EpicGame]>>,
}

impl DiscoverState {
    #[must_use]
    pub fn new() -> Self {
        Self {
            app: OnceLock::new(),
            caps: OnceLock::new(),
            chess_daily: Cache::builder()
                .max_capacity(1)
                .time_to_live(Duration::from_hours(1))
                .build(),
            chess_by_id: Cache::builder()
                .max_capacity(32)
                .time_to_live(Duration::from_secs(7 * 24 * HOUR))
                .build(),
            chess_png: Cache::builder()
                .max_capacity(8)
                .time_to_live(Duration::from_secs(26 * HOUR))
                .build(),
            chess_blocked_until: AtomicI64::new(0),
            gamerpower: Cache::builder()
                .max_capacity(16)
                .time_to_live(Duration::from_mins(30))
                .build(),
            epic: Cache::builder()
                .max_capacity(1)
                .time_to_live(Duration::from_mins(15))
                .build(),
        }
    }

    pub fn set_app(&self, app: Arc<AppState>) {
        let _ = self.app.set(app);
    }

    #[must_use]
    pub fn app(&self) -> Option<&Arc<AppState>> {
        self.app.get()
    }

    pub fn set_caps(&self, caps: Arc<Capabilities>) {
        let _ = self.caps.set(caps);
    }

    #[must_use]
    pub fn caps(&self) -> Option<&Arc<Capabilities>> {
        self.caps.get()
    }

    pub async fn daily_puzzle(
        &self,
        http: &reqwest::Client,
        now: Timestamp,
    ) -> Result<Arc<DailyPuzzle>> {
        if self.chess_blocked(now.as_second()) {
            return Err(DiscoverError::ChessBusy);
        }
        let puzzle = self
            .chess_daily
            .try_get_with(chess::today(now), async {
                let fetched =
                    fetch::get(http, chess::DAILY_URL, chess::MAX_BODY).await?;
                chess::parse_daily(&fetched.body).map(Arc::new)
            })
            .await
            .map_err(|source| {
                self.block_chess(now.as_second());
                if matches!(*source, FetchError::RateLimited) {
                    DiscoverError::ChessBusy
                } else {
                    DiscoverError::Fetch { provider: "Lichess", source }
                }
            })?;
        self.chess_by_id.insert(puzzle.id.clone(), Arc::clone(&puzzle)).await;
        Ok(puzzle)
    }

    pub async fn puzzle_by_id(
        &self,
        http: &reqwest::Client,
        id: &str,
        now: Timestamp,
    ) -> Result<Option<Arc<DailyPuzzle>>> {
        if let Some(puzzle) = self.chess_by_id.get(id).await {
            return Ok(Some(puzzle));
        }
        let puzzle = self.daily_puzzle(http, now).await?;
        Ok((puzzle.id == id).then_some(puzzle))
    }

    pub async fn chess_png(&self, puzzle: &DailyPuzzle) -> Result<Arc<[u8]>> {
        self.chess_png
            .try_get_with(puzzle.id.clone(), async {
                let svg = board_svg::render(&puzzle.position, puzzle.last_move);
                Renderer::shared()?
                    .render(
                        svg.markup,
                        svg.canvas,
                        Vec::new(),
                        board_svg::raster_limits(),
                    )
                    .await
                    .map(Arc::<[u8]>::from)
            })
            .await
            .map_err(DiscoverError::Render)
    }

    pub async fn giveaways(
        &self,
        http: &reqwest::Client,
        store: Store,
    ) -> Result<Arc<[Giveaway]>> {
        let url = freegames::gamerpower_url(store);
        self.gamerpower
            .try_get_with(url.clone(), async {
                let fetched =
                    fetch::get(http, &url, freegames::GAMERPOWER_MAX_BODY).await?;
                freegames::parse_gamerpower(fetched.status, &fetched.body)
                    .map(Arc::<[Giveaway]>::from)
            })
            .await
            .map_err(|source| DiscoverError::Fetch {
                provider: "GamerPower",
                source,
            })
    }

    pub async fn epic_offers(
        &self,
        http: &reqwest::Client,
        now: Timestamp,
    ) -> Result<EpicOffers> {
        let games = self
            .epic
            .try_get_with((), async {
                let fetched =
                    fetch::get(http, freegames::EPIC_URL, freegames::EPIC_MAX_BODY)
                        .await?;
                freegames::parse_epic(&fetched.body).map(Arc::<[EpicGame]>::from)
            })
            .await
            .map_err(|source| DiscoverError::Fetch {
                provider: "the Epic Games Store",
                source,
            })?;
        Ok(freegames::classify(&games, now))
    }

    #[must_use]
    pub fn chess_blocked(&self, now_unix: i64) -> bool {
        now_unix < self.chess_blocked_until.load(Ordering::Relaxed)
    }

    pub fn block_chess(&self, now_unix: i64) {
        self.chess_blocked_until
            .store(now_unix.saturating_add(BLOCK_SECONDS), Ordering::Relaxed);
    }
}

impl Default for DiscoverState {
    fn default() -> Self {
        Self::new()
    }
}
